//! M1 gate playthrough against the real OpenAI API (docs/M1_PLAN.md, slice 6).
//!
//! Ignored by default and skipped unless `DUNGEON404_PAID_TESTS=1`. Needs
//! the API key in the configured variable (default `OPENAI_API_KEY`). Uses
//! `config.toml` at the workspace root if present, else the defaults.
//!
//! ```text
//! set -a; . ./.env; set +a
//! DUNGEON404_PAID_TESTS=1 cargo test -p dungeon404-infrastructure \
//!     --test playthrough_live -- --ignored --nocapture
//! ```
//!
//! A scripted player goes through the gate checklist on a journal file, the
//! way the TUI does: a new campaign; the generated floor package; the
//! opening; a conversation with a major character; save and load (a fresh
//! store and session from the file); a second conversation with the same
//! character, whose profile must not change; a fight; the generated quest;
//! a beat whose connection drops mid-request (canon and journal unchanged,
//! the save reopens, play continues); the exit pass; the exit. Finally the
//! journal replays from genesis without a provider. Spending is capped at
//! $1 by the ledger. Per-beat latency and cost are printed for the report.
//!
//! The network cut here is simulated by a local server that drops the
//! connection after reading the request. A real interface going down while
//! the TUI waits is left to the manual run.

use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dungeon404_application::presentation::describe_all;
use dungeon404_application::{
    Beat, BeatPolicy, GameSession, JournalStore, NarrativeOutcome, RequestStatus,
};
use dungeon404_domain::{
    CharacterId, Direction, ItemLocation, PlayerCommand, Pos, QuestPrimitive, QuestStatus, Tier,
    World, map::Tile,
};
use dungeon404_infrastructure::openai::micros_to_usd;
use dungeon404_infrastructure::{
    ApiKey, BudgetLedger, Caps, Config, NarrativeWorker, OpenAiProvider, OpenAiSettings,
    SqliteJournal, WorkerConfig,
};
use dungeon404_narrative::NarrativePurpose;

const MAX_STEPS: usize = 800;

/// One line of the per-beat table.
struct BeatRow {
    label: String,
    verdict: String,
    calls: u32,
    seconds: f64,
    cost_micros: u64,
}

struct Run {
    db: PathBuf,
    session: GameSession<SqliteJournal>,
    worker: NarrativeWorker,
    budget: Arc<BudgetLedger>,
    policy: BeatPolicy,
    rows: Vec<BeatRow>,
    steps: usize,
}

fn log(line: impl AsRef<str>) {
    eprintln!("{}", line.as_ref());
}

impl Run {
    fn world(&self) -> &World {
        self.session.world()
    }

    fn spent(&self) -> u64 {
        self.budget.spend().expect("spend").session
    }

    /// Run one beat through `worker` (the live one unless given another).
    fn beat_on(
        &mut self,
        purpose: NarrativePurpose,
        label: &str,
        other: Option<&mut NarrativeWorker>,
    ) -> NarrativeOutcome {
        let started = Instant::now();
        let before = self.spent();
        let mut beat: Beat = self
            .session
            .start_beat(purpose, self.policy)
            .expect("start beat");
        let worker = match other {
            Some(w) => w,
            None => &mut self.worker,
        };
        let mut calls = 0;
        let outcome = loop {
            calls += 1;
            let id = beat.request().request_id.clone();
            worker.submit(beat.request().clone());
            let d = worker
                .recv_timeout(Duration::from_secs(300))
                .expect("provider answered within 5 minutes");
            let raw = d.response.as_ref().map(|r| r.output.clone()).ok();
            let outcome = self
                .session
                .advance_beat(&mut beat, d.response)
                .expect("advance");
            let record = self
                .session
                .store()
                .request(self.session.campaign().id, &id)
                .expect("store")
                .expect("record");
            log(format!(
                "    attempt {calls}: {:?} {}",
                record.status,
                record.detail.unwrap_or_default()
            ));
            if record.status == RequestStatus::Rejected
                && std::env::var_os("DUNGEON404_SHOW_REJECTED").is_some()
                && let Some(raw) = raw
            {
                log(format!("    output: {raw}"));
            }
            if let Some(outcome) = outcome {
                break outcome;
            }
        };
        let verdict = match &outcome {
            NarrativeOutcome::Accepted(c) => {
                for line in describe_all(self.session.world(), &c.events) {
                    log(format!("  > {line}"));
                }
                format!("accepted at {}", c.revision)
            }
            NarrativeOutcome::Failed(e) => format!("failed: {e}"),
            other => format!("{other:?}"),
        };
        let row = BeatRow {
            label: label.to_owned(),
            verdict,
            calls,
            seconds: started.elapsed().as_secs_f64(),
            cost_micros: self.spent().saturating_sub(before),
        };
        log(format!(
            "  [{}] {}; {} call(s), {:.1}s, ${:.4}",
            row.label,
            row.verdict,
            row.calls,
            row.seconds,
            micros_to_usd(row.cost_micros)
        ));
        self.rows.push(row);
        outcome
    }

    fn beat(&mut self, purpose: NarrativePurpose, label: &str) -> NarrativeOutcome {
        self.beat_on(purpose, label, None)
    }

    /// A player command; dialogue triggers run as live beats.
    fn act(&mut self, command: PlayerCommand) {
        self.steps += 1;
        assert!(self.steps <= MAX_STEPS, "step budget exceeded");
        let out = self.session.execute_player(command).expect("command");
        for line in describe_all(self.session.world(), &out.committed.events) {
            log(format!("  . {line}"));
        }
        for t in out.triggers {
            let label = match &t {
                NarrativePurpose::Dialogue { speaker } => format!("dialogue {speaker}"),
                other => format!("{other:?}"),
            };
            self.beat(t, &label);
        }
    }

    fn alive(&self) -> bool {
        !self.world().player().is_defeated()
    }

    fn fight_adjacent(&mut self) -> bool {
        let me = self.world().player().position;
        let dir = Direction::ALL.into_iter().find(|d| {
            me.step(*d)
                .and_then(|p| self.world().living_character_at(p))
                .is_some_and(|c| c.is_hostile())
        });
        match dir {
            Some(dir) => {
                self.act(PlayerCommand::Move { dir });
                true
            }
            None => false,
        }
    }

    /// Walk onto (or next to) `target`, fighting whatever blocks the way.
    /// Returns whether the player arrived.
    fn go(&mut self, target: impl Fn(&World) -> Option<Pos>, adjacent: bool) -> bool {
        loop {
            if !self.alive() {
                return false;
            }
            if self.fight_adjacent() {
                continue;
            }
            let Some(t) = target(self.world()) else {
                return false;
            };
            let w = self.world();
            let step = if adjacent {
                w.step_toward_adjacent(t)
            } else {
                w.step_toward(t)
            };
            match step {
                Some(dir) => self.act(PlayerCommand::Move { dir }),
                None => {
                    let me = w.player().position;
                    return if adjacent { me.is_adjacent(t) } else { me == t };
                }
            }
        }
    }

    /// Close the store and open the campaign again from the file, as a
    /// restarted game would. The worker (and its provider) survive.
    fn save_and_load(&mut self) {
        let id = self.session.campaign().id;
        let before = self.world().clone();
        let store = SqliteJournal::open(&self.db).expect("reopen journal");
        let reopened = GameSession::open(store, id).expect("load campaign");
        assert!(
            *reopened.world() == before,
            "loaded world differs from the saved one"
        );
        self.session = reopened;
        log(format!(
            "  save/load: reopened at {}, world identical",
            self.world().revision()
        ));
    }
}

/// A local endpoint that reads the start of each request and then drops
/// the connection, like a network that dies mid-beat.
fn dropping_endpoint() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            drop(stream);
        }
    });
    format!("http://{addr}")
}

fn exit_pos(w: &World) -> Option<Pos> {
    let m = w.map();
    (0..m.height())
        .flat_map(|y| (0..m.width()).map(move |x| Pos::new(x, y)))
        .find(|p| m.tile(*p) == Tile::Exit)
}

fn floor_pos(w: &World, item: dungeon404_domain::ItemId) -> Option<Pos> {
    match w.item(item)?.location {
        ItemLocation::Floor { at } => Some(at),
        _ => None,
    }
}

#[test]
#[ignore = "paid: needs DUNGEON404_PAID_TESTS=1 and an API key; run with --ignored"]
fn live_gate_playthrough() {
    if std::env::var("DUNGEON404_PAID_TESTS").as_deref() != Ok("1") {
        eprintln!("skipped: set DUNGEON404_PAID_TESTS=1 to run the paid playthrough");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config.toml");
    let config = Config::load(&root, false).expect("config");
    let var = &config.openai.api_key_env;
    let key = std::env::var(var)
        .ok()
        .and_then(ApiKey::new)
        .unwrap_or_else(|| panic!("{var} is not set"));
    let seed: u64 = std::env::var("DUNGEON404_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(4040);

    let db = Path::new(env!("CARGO_TARGET_TMPDIR")).join("playthrough_live.sqlite3");
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", db.display()));
    }
    let session =
        GameSession::new_campaign(SqliteJournal::open(&db).expect("db"), seed).expect("campaign");
    let budget = Arc::new(
        BudgetLedger::open(&db, session.campaign().id, Caps::from_usd(1.0, 1.0)).expect("ledger"),
    );
    let settings = OpenAiSettings::from_config(&config);
    let provider = Arc::new(
        OpenAiProvider::new(
            key.clone(),
            settings.clone(),
            config.pricing(),
            Arc::clone(&budget),
        )
        .expect("provider"),
    );
    let worker = NarrativeWorker::new(provider, config.worker()).expect("worker");
    log(format!(
        "seed {seed}; director {} ({}), actor {} ({}); journal {}",
        settings.director.model,
        settings.director.reasoning.as_str(),
        settings.actor.model,
        settings.actor.reasoning.as_str(),
        db.display()
    ));
    let mut run = Run {
        db: db.clone(),
        session,
        worker,
        budget: Arc::clone(&budget),
        policy: BeatPolicy {
            repairs: config.openai.max_repair_attempts,
            ..BeatPolicy::default()
        },
        rows: Vec::new(),
        steps: 0,
    };

    // 1. Floor package and opening.
    log("== floor preparation");
    let out = run.beat(NarrativePurpose::FloorPreparation, "floor package");
    assert!(matches!(out, NarrativeOutcome::Accepted(_)), "{out:?}");
    log(format!(
        "theme: {}",
        run.world().floor_theme().unwrap_or("?")
    ));
    for c in run.world().characters().filter(|c| c.tier != Tier::Generic) {
        log(format!(
            "  {} {} ({:?}, {}, hostile: {})",
            c.id,
            c.identity.name,
            c.tier,
            c.archetype,
            c.is_hostile()
        ));
    }
    let hostiles = run.world().characters().filter(|c| c.is_hostile()).count();
    let quests = run.world().quests().count();
    log(format!("hostiles: {hostiles}; quests: {quests}"));
    if run.session.needs_opening() {
        log("== opening");
        run.beat(NarrativePurpose::Opening, "opening");
    }

    // 2. Talk to a major character, save and load, talk again.
    let npc: CharacterId = run
        .world()
        .characters()
        .filter(|c| c.is_alive() && !c.is_hostile())
        .min_by_key(|c| (c.tier != Tier::Major, c.id))
        .expect("a friendly character")
        .id;
    let profile = run.world().character(npc).expect("npc").clone();
    log(format!(
        "== conversation 1 with {} {} ({:?})",
        npc, profile.identity.name, profile.tier
    ));
    let at = move |w: &World| w.character(npc).map(|c| c.position);
    assert!(run.go(at, true), "reached {npc}");
    run.act(PlayerCommand::Talk { target: npc });

    log("== save and load");
    run.save_and_load();
    let same = |a: &dungeon404_domain::Character, b: &dungeon404_domain::Character| {
        a.identity == b.identity
            && a.psychology == b.psychology
            && a.archetype == b.archetype
            && a.tier == b.tier
            && a.faction == b.faction
            && a.profile_revision == b.profile_revision
    };
    assert!(
        same(&profile, run.world().character(npc).expect("npc")),
        "profile changed across save/load"
    );

    log(format!("== conversation 2 with {npc}"));
    assert!(run.go(at, true), "reached {npc} again");
    run.act(PlayerCommand::Talk { target: npc });
    let after = run.world().character(npc).expect("npc");
    assert!(same(&profile, after), "profile changed after dialogue");
    log(format!(
        "  identity stable: {} / {} / {}; interactions {}",
        after.identity.name, after.identity.species, after.identity.voice, after.interactions
    ));

    // 3. Fight the nearest hostile, if any is left (the walk may already
    // have gone through one).
    let fallen = run
        .world()
        .characters()
        .filter(|c| c.is_hostile() && !c.is_alive())
        .count();
    log(format!("== hostiles defeated so far: {fallen}"));
    let me = run.world().player().position;
    let target = run
        .world()
        .characters()
        .filter(|c| c.is_alive() && c.is_hostile())
        .min_by_key(|c| {
            (
                me.x.abs_diff(c.position.x) + me.y.abs_diff(c.position.y),
                c.id,
            )
        })
        .map(|c| c.id);
    match target {
        Some(foe) => {
            log(format!("== fight {foe}"));
            let at = move |w: &World| {
                w.character(foe)
                    .filter(|c| c.is_alive())
                    .map(|c| c.position)
            };
            run.go(at, true);
            while run.alive() && at(run.world()).is_some() && run.fight_adjacent() {}
            log(format!(
                "  foe alive: {}; player hp {}/{}, xp {}",
                at(run.world()).is_some(),
                run.world().player().hp,
                run.world().player().max_hp,
                run.world().player().xp
            ));
            assert!(run.alive(), "player died in the fight");
        }
        None => log("== fight: no hostile left on this floor"),
    }

    // 4. The generated quest(s).
    let active: Vec<_> = run
        .world()
        .quests()
        .filter(|q| q.status == QuestStatus::Active)
        .map(|q| (q.id, q.giver, q.primitive.clone()))
        .collect();
    log(format!("== quests: {} active", active.len()));
    for (qid, giver, primitive) in active {
        // M1 has only the retrieve primitive.
        let QuestPrimitive::Retrieve { item, .. } = primitive;
        let item_at = move |w: &World| floor_pos(w, item);
        if item_at(run.world()).is_some() {
            assert!(run.go(item_at, false), "reached quest item");
            run.act(PlayerCommand::PickUp);
        }
        let giver_at = move |w: &World| w.character(giver).map(|c| c.position);
        assert!(run.go(giver_at, true), "reached quest giver");
        run.act(PlayerCommand::Give { item, to: giver });
        let status = run.world().quests().find(|q| q.id == qid).map(|q| q.status);
        log(format!("  {qid}: {status:?}"));
    }

    // 5. Network drops mid-beat.
    log("== outage mid-beat");
    let revision = run.world().revision();
    let hash = run.world().state_hash().expect("hash");
    let mut dead_settings = settings.clone();
    dead_settings.base_url = dropping_endpoint();
    let dead = Arc::new(
        OpenAiProvider::new(key, dead_settings, config.pricing(), Arc::clone(&budget))
            .expect("provider"),
    );
    let mut dead_worker = NarrativeWorker::new(
        dead,
        WorkerConfig {
            timeout: Duration::from_secs(10),
            ..config.worker()
        },
    )
    .expect("worker");
    let out = run.beat_on(
        NarrativePurpose::Dialogue { speaker: npc },
        "dialogue (network down)",
        Some(&mut dead_worker),
    );
    drop(dead_worker);
    assert!(matches!(out, NarrativeOutcome::Failed(_)), "{out:?}");
    assert_eq!(run.world().revision(), revision, "canon unchanged");
    assert_eq!(run.world().state_hash().expect("hash"), hash);
    run.session.verify_journal().expect("journal intact");
    run.save_and_load();
    // The request was sent and no answer came: its cost is unknown, so the
    // ledger keeps the reservation (docs/OPENAI.md) rather than guessing.
    let unknown = run.budget.spend().expect("spend").reserved;
    log(format!(
        "  canon unchanged, journal verified, save reopened; ${:.4} stays reserved (cost unknown)",
        micros_to_usd(unknown)
    ));
    log("== conversation 3 (network back)");
    let out = run.beat(
        NarrativePurpose::Dialogue { speaker: npc },
        "dialogue (recovered)",
    );
    assert!(matches!(out, NarrativeOutcome::Accepted(_)), "{out:?}");

    // 6. Exit pass, exit.
    log("== exit");
    let pass_tpl = run.world().exit_pass().to_owned();
    let pass = run
        .world()
        .items()
        .find(|i| i.template == pass_tpl)
        .map(|i| i.id);
    if let Some(pass) = pass {
        let at = move |w: &World| floor_pos(w, pass);
        if at(run.world()).is_some() {
            assert!(run.go(at, false), "reached exit pass");
            run.act(PlayerCommand::PickUp);
        }
    }
    assert!(run.go(exit_pos, false), "reached exit");
    run.act(PlayerCommand::Descend);
    assert!(run.world().is_floor_completed(), "floor completed");

    // 7. Replay without a provider, from the file.
    run.save_and_load();
    let replay = run.session.verify_journal().expect("replay");
    let spend = run.budget.spend().expect("spend");
    assert_eq!(
        spend.reserved, unknown,
        "every answered call settled; only the dropped one stays reserved"
    );

    let fallen = run
        .world()
        .characters()
        .filter(|c| c.is_hostile() && !c.is_alive())
        .count();
    assert!(hostiles == 0 || fallen > 0, "fought at least one hostile");
    log("\n== summary");
    log(format!(
        "seed {seed}; {} player commands; {fallen}/{hostiles} hostiles defeated; {} journal entries replayed, final {}, hash {}",
        run.steps, replay.entries, replay.final_revision, replay.final_hash
    ));
    log("| beat | outcome | calls | seconds | cost (USD) |");
    log("|---|---|---|---|---|");
    for r in &run.rows {
        log(format!(
            "| {} | {} | {} | {:.1} | {:.4} |",
            r.label,
            r.verdict,
            r.calls,
            r.seconds,
            micros_to_usd(r.cost_micros)
        ));
    }
    log(format!(
        "total ${:.4} (settled ${:.4}, reserved ${:.4})",
        micros_to_usd(spend.session),
        micros_to_usd(spend.session.saturating_sub(spend.reserved)),
        micros_to_usd(spend.reserved)
    ));
}
