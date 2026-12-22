//! SQLite journal store.

use std::path::{Path, PathBuf};

use dungeon404_application::{
    CampaignId, CampaignRecord, Commit, JournalEntry, JournalStore, RequestRecord, RequestStatus,
    SNAPSHOT_INTERVAL, Snapshot, StoreError, Upgrade, Version,
};
use dungeon404_domain::{EVENT_SCHEMA_VERSION, RequestId, StateHash, WorldRevision};
use dungeon404_narrative::Usage;
use rusqlite::{Connection, OptionalExtension, params};

/// Current database schema version (`PRAGMA user_version`).
pub const DB_SCHEMA_VERSION: i64 = 3;

const MIGRATION_1: &str = r"
CREATE TABLE campaigns (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    seed            TEXT    NOT NULL,
    ruleset_version INTEGER NOT NULL,
    content_version TEXT    NOT NULL,
    genesis_hash    TEXT    NOT NULL
);
CREATE TABLE journal_entries (
    campaign_id INTEGER NOT NULL REFERENCES campaigns(id),
    revision    INTEGER NOT NULL,
    command     TEXT    NOT NULL,
    state_hash  TEXT    NOT NULL,
    PRIMARY KEY (campaign_id, revision)
);
CREATE TABLE events (
    campaign_id INTEGER NOT NULL,
    revision    INTEGER NOT NULL,
    sequence    INTEGER NOT NULL,
    type        TEXT    NOT NULL,
    version     INTEGER NOT NULL,
    payload     TEXT    NOT NULL,
    PRIMARY KEY (campaign_id, revision, sequence),
    FOREIGN KEY (campaign_id, revision) REFERENCES journal_entries(campaign_id, revision)
);
CREATE TABLE snapshots (
    campaign_id INTEGER NOT NULL REFERENCES campaigns(id),
    revision    INTEGER NOT NULL,
    state_json  TEXT    NOT NULL,
    state_hash  TEXT    NOT NULL,
    PRIMARY KEY (campaign_id, revision)
);
CREATE TABLE narrative_requests (
    campaign_id    INTEGER NOT NULL REFERENCES campaigns(id),
    request_id     TEXT    NOT NULL,
    base_revision  INTEGER NOT NULL,
    purpose        TEXT    NOT NULL,
    status         TEXT    NOT NULL,
    model          TEXT,
    prompt_version TEXT    NOT NULL,
    schema_version INTEGER NOT NULL,
    input_tokens   INTEGER,
    output_tokens  INTEGER,
    detail         TEXT,
    PRIMARY KEY (campaign_id, request_id)
);
CREATE TABLE accepted_proposals (
    campaign_id    INTEGER NOT NULL REFERENCES campaigns(id),
    request_id     TEXT    NOT NULL,
    revision       INTEGER NOT NULL,
    purpose        TEXT    NOT NULL,
    model          TEXT    NOT NULL,
    prompt_version TEXT    NOT NULL,
    schema_version INTEGER NOT NULL,
    raw_output     TEXT    NOT NULL,
    input_tokens   INTEGER NOT NULL,
    output_tokens  INTEGER NOT NULL,
    PRIMARY KEY (campaign_id, request_id),
    FOREIGN KEY (campaign_id, revision) REFERENCES journal_entries(campaign_id, revision)
);
";

/// Save upgrades (M5 slice 1, ADR 0009).
const MIGRATION_3: &str = r"
CREATE TABLE upgrades (
    campaign_id  INTEGER NOT NULL REFERENCES campaigns(id),
    revision     INTEGER NOT NULL,
    from_ruleset INTEGER NOT NULL,
    from_content TEXT    NOT NULL,
    to_ruleset   INTEGER NOT NULL,
    to_content   TEXT    NOT NULL,
    state_json   TEXT    NOT NULL,
    state_hash   TEXT    NOT NULL,
    id           INTEGER PRIMARY KEY AUTOINCREMENT
);
";

/// Checkpoints kept besides genesis and the head (ADR 0002, decision 8).
const KEPT_CHECKPOINTS: u32 = 3;

fn backend(e: rusqlite::Error) -> StoreError {
    StoreError::Backend(e.to_string())
}

fn json_err(e: serde_json::Error) -> StoreError {
    StoreError::Corrupt(e.to_string())
}

fn rev_to_sql(r: WorldRevision) -> Result<i64, StoreError> {
    i64::try_from(r.get()).map_err(|_| StoreError::Corrupt("revision overflow".into()))
}

fn rev_from_sql(v: i64) -> Result<WorldRevision, StoreError> {
    u64::try_from(v)
        .map(WorldRevision::new)
        .map_err(|_| StoreError::Corrupt("negative revision".into()))
}

fn hash_from_sql(s: String) -> Result<StateHash, StoreError> {
    StateHash::try_from(s).map_err(StoreError::Corrupt)
}

pub struct SqliteJournal {
    conn: Connection,
    /// `None` in memory: nothing to back up.
    path: Option<PathBuf>,
}

impl SqliteJournal {
    /// Open (creating if needed) a journal file and migrate it.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let conn = Connection::open(path).map_err(backend)?;
        Self::init(conn, Some(path))
    }

    /// In-memory journal for tests and throwaway sessions.
    pub fn in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory().map_err(backend)?;
        Self::init(conn, None)
    }

    fn init(conn: Connection, path: Option<&Path>) -> Result<Self, StoreError> {
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(backend)?;
        conn.pragma_update(None, "synchronous", "FULL")
            .map_err(backend)?;
        // The budget ledger writes through its own connection.
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(backend)?;
        let mut store = Self {
            conn,
            path: path.map(Path::to_path_buf),
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<(), StoreError> {
        let version: i64 = self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(backend)?;
        if version > DB_SCHEMA_VERSION {
            return Err(StoreError::Corrupt(format!(
                "database schema v{version} is newer than this build (v{DB_SCHEMA_VERSION})"
            )));
        }
        if version == DB_SCHEMA_VERSION {
            return Ok(());
        }
        // Back up an existing, older database before touching it.
        if version > 0 {
            self.back_up(&format!("v{version}"))?;
        }
        let tx = self.conn.transaction().map_err(backend)?;
        if version < 1 {
            tx.execute_batch(MIGRATION_1).map_err(backend)?;
        }
        if version < 2 {
            // Budget ledger (M1 slice 5).
            tx.execute_batch(crate::budget::BUDGET_DDL)
                .map_err(backend)?;
        }
        if version < 3 {
            tx.execute_batch(MIGRATION_3).map_err(backend)?;
        }
        tx.pragma_update(None, "user_version", DB_SCHEMA_VERSION)
            .map_err(backend)?;
        tx.commit().map_err(backend)
    }

    /// Copy the database next to itself as `<name>.<label>.bak`, never over
    /// an existing file.
    fn back_up(&self, label: &str) -> Result<(), StoreError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let free = (0u32..1000)
            .map(|n| match n {
                0 => path.with_extension(format!("{label}.bak")),
                n => path.with_extension(format!("{label}.{n}.bak")),
            })
            .find(|p| !p.exists())
            .ok_or_else(|| StoreError::Backend("too many backups of this save".into()))?;
        self.conn
            .execute("VACUUM INTO ?1", params![free.to_string_lossy()])
            .map_err(backend)?;
        Ok(())
    }

    fn snapshot_before(
        &self,
        campaign: CampaignId,
        before: i64,
    ) -> Result<Option<Snapshot>, StoreError> {
        self.conn
            .query_row(
                "SELECT revision, state_json, state_hash FROM snapshots
                 WHERE campaign_id = ?1 AND revision < ?2
                 ORDER BY revision DESC LIMIT 1",
                params![campaign.0, before],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(backend)?
            .map(|(rev, json, hash)| {
                Ok(Snapshot {
                    revision: rev_from_sql(rev)?,
                    state_json: json,
                    state_hash: hash_from_sql(hash)?,
                })
            })
            .transpose()
    }

    fn head(conn: &Connection, campaign: CampaignId) -> Result<WorldRevision, StoreError> {
        let v: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(revision), 0) FROM journal_entries WHERE campaign_id = ?1",
                params![campaign.0],
                |r| r.get(0),
            )
            .map_err(backend)?;
        rev_from_sql(v)
    }

    /// Accepted raw outputs in commit order (audit and debugging).
    pub fn accepted_outputs(
        &self,
        campaign: CampaignId,
    ) -> Result<Vec<(String, String)>, StoreError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT request_id, raw_output FROM accepted_proposals
                 WHERE campaign_id = ?1 ORDER BY revision",
            )
            .map_err(backend)?;
        let rows = stmt
            .query_map(params![campaign.0], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(backend)?;
        rows.collect::<Result<_, _>>().map_err(backend)
    }

    /// Raw connection for fault-injection tests.
    #[doc(hidden)]
    pub fn connection_for_tests(&self) -> &Connection {
        &self.conn
    }
}

fn write_request(
    conn: &Connection,
    campaign: CampaignId,
    r: &RequestRecord,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO narrative_requests
            (campaign_id, request_id, base_revision, purpose, status, model,
             prompt_version, schema_version, input_tokens, output_tokens, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT (campaign_id, request_id) DO UPDATE SET
            status = excluded.status, model = excluded.model,
            input_tokens = excluded.input_tokens, output_tokens = excluded.output_tokens,
            detail = excluded.detail",
        params![
            campaign.0,
            r.request_id.as_str(),
            rev_to_sql(r.base_revision)?,
            r.purpose,
            r.status.as_str(),
            r.model,
            r.prompt_version,
            r.schema_version,
            r.usage.map(|u| u.input_tokens),
            r.usage.map(|u| u.output_tokens),
            r.detail,
        ],
    )
    .map_err(backend)?;
    Ok(())
}

impl JournalStore for SqliteJournal {
    fn create_campaign(
        &mut self,
        seed: u64,
        ruleset_version: u32,
        content_version: &str,
        genesis: &Snapshot,
    ) -> Result<CampaignRecord, StoreError> {
        let tx = self.conn.transaction().map_err(backend)?;
        tx.execute(
            "INSERT INTO campaigns (seed, ruleset_version, content_version, genesis_hash)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                seed.to_string(),
                ruleset_version,
                content_version,
                genesis.state_hash.to_string()
            ],
        )
        .map_err(backend)?;
        let id = CampaignId(tx.last_insert_rowid());
        tx.execute(
            "INSERT INTO snapshots (campaign_id, revision, state_json, state_hash)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                id.0,
                rev_to_sql(genesis.revision)?,
                genesis.state_json,
                genesis.state_hash.to_string()
            ],
        )
        .map_err(backend)?;
        tx.commit().map_err(backend)?;
        Ok(CampaignRecord {
            id,
            seed,
            ruleset_version,
            content_version: content_version.to_owned(),
            genesis_hash: genesis.state_hash,
        })
    }

    fn campaign(&self, id: CampaignId) -> Result<CampaignRecord, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT seed, ruleset_version, content_version, genesis_hash
                 FROM campaigns WHERE id = ?1",
                params![id.0],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, u32>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()
            .map_err(backend)?
            .ok_or_else(|| StoreError::NotFound(format!("campaign {id}")))?;
        Ok(CampaignRecord {
            id,
            seed: row
                .0
                .parse()
                .map_err(|_| StoreError::Corrupt("campaign seed".into()))?,
            ruleset_version: row.1,
            content_version: row.2,
            genesis_hash: hash_from_sql(row.3)?,
        })
    }

    fn latest_campaign(&self) -> Result<Option<CampaignRecord>, StoreError> {
        let id: Option<i64> = self
            .conn
            .query_row("SELECT MAX(id) FROM campaigns", [], |r| r.get(0))
            .map_err(backend)?;
        id.map(|id| self.campaign(CampaignId(id))).transpose()
    }

    fn append(&mut self, campaign: CampaignId, commit: &Commit) -> Result<(), StoreError> {
        let tx = self.conn.transaction().map_err(backend)?;
        let head = Self::head(&tx, campaign)?;
        let expected = WorldRevision::new(head.get().saturating_add(1));
        let entry = &commit.entry;
        if entry.revision != expected {
            return Err(StoreError::Conflict {
                expected: WorldRevision::new(entry.revision.get().saturating_sub(1)),
                found: head,
            });
        }
        let revision = rev_to_sql(entry.revision)?;
        tx.execute(
            "INSERT INTO journal_entries (campaign_id, revision, command, state_hash)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                campaign.0,
                revision,
                serde_json::to_string(&entry.command).map_err(json_err)?,
                entry.state_hash.to_string()
            ],
        )
        .map_err(backend)?;
        for (seq, event) in entry.events.iter().enumerate() {
            tx.execute(
                "INSERT INTO events (campaign_id, revision, sequence, type, version, payload)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    campaign.0,
                    revision,
                    i64::try_from(seq).map_err(|_| StoreError::Corrupt("sequence".into()))?,
                    event.kind(),
                    EVENT_SCHEMA_VERSION,
                    serde_json::to_string(event).map_err(json_err)?
                ],
            )
            .map_err(backend)?;
        }
        if let Some(a) = &commit.accepted {
            let inserted = tx
                .execute(
                    "INSERT INTO accepted_proposals
                    (campaign_id, request_id, revision, purpose, model, prompt_version,
                     schema_version, raw_output, input_tokens, output_tokens)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT DO NOTHING",
                    params![
                        campaign.0,
                        a.request_id.as_str(),
                        revision,
                        a.purpose,
                        a.model,
                        a.prompt_version,
                        a.schema_version,
                        a.raw_output,
                        a.usage.input_tokens,
                        a.usage.output_tokens
                    ],
                )
                .map_err(backend)?;
            if inserted == 0 {
                return Err(StoreError::DuplicateRequest);
            }
            tx.execute(
                "UPDATE narrative_requests SET status = ?3, model = ?4,
                    input_tokens = ?5, output_tokens = ?6, detail = NULL
                 WHERE campaign_id = ?1 AND request_id = ?2",
                params![
                    campaign.0,
                    a.request_id.as_str(),
                    RequestStatus::Accepted.as_str(),
                    a.model,
                    a.usage.input_tokens,
                    a.usage.output_tokens
                ],
            )
            .map_err(backend)?;
        }
        if let Some(s) = &commit.snapshot {
            tx.execute(
                "INSERT INTO snapshots (campaign_id, revision, state_json, state_hash)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    campaign.0,
                    rev_to_sql(s.revision)?,
                    s.state_json,
                    s.state_hash.to_string()
                ],
            )
            .map_err(backend)?;
            let interval = i64::try_from(SNAPSHOT_INTERVAL)
                .map_err(|_| StoreError::Corrupt("interval".into()))?;
            tx.execute(
                "DELETE FROM snapshots WHERE campaign_id = ?1
                 AND revision > 0 AND revision < ?2
                 AND revision NOT IN (SELECT revision FROM snapshots
                    WHERE campaign_id = ?1 AND revision % ?3 = 0
                    ORDER BY revision DESC LIMIT ?4)",
                params![campaign.0, revision, interval, KEPT_CHECKPOINTS],
            )
            .map_err(backend)?;
        }
        tx.commit().map_err(backend)
    }

    fn entries_after(
        &self,
        campaign: CampaignId,
        after: WorldRevision,
    ) -> Result<Vec<JournalEntry>, StoreError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT revision, command, state_hash FROM journal_entries
                 WHERE campaign_id = ?1 AND revision > ?2 ORDER BY revision",
            )
            .map_err(backend)?;
        let rows: Vec<(i64, String, String)> = stmt
            .query_map(params![campaign.0, rev_to_sql(after)?], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(backend)?
            .collect::<Result<_, _>>()
            .map_err(backend)?;
        let mut events_stmt = self
            .conn
            .prepare(
                "SELECT version, payload FROM events
                 WHERE campaign_id = ?1 AND revision = ?2 ORDER BY sequence",
            )
            .map_err(backend)?;
        let mut out = Vec::with_capacity(rows.len());
        for (revision, command, hash) in rows {
            let events = events_stmt
                .query_map(params![campaign.0, revision], |r| {
                    Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(backend)?
                .map(|row| {
                    let (version, payload) = row.map_err(backend)?;
                    if version != EVENT_SCHEMA_VERSION {
                        return Err(StoreError::Corrupt(format!(
                            "event schema v{version} needs migration"
                        )));
                    }
                    serde_json::from_str(&payload).map_err(json_err)
                })
                .collect::<Result<Vec<_>, _>>()?;
            out.push(JournalEntry {
                revision: rev_from_sql(revision)?,
                command: serde_json::from_str(&command).map_err(json_err)?,
                events,
                state_hash: hash_from_sql(hash)?,
            });
        }
        Ok(out)
    }

    fn latest_snapshot(&self, campaign: CampaignId) -> Result<Option<Snapshot>, StoreError> {
        self.snapshot_before(campaign, i64::MAX)
    }

    fn latest_checkpoint(&self, campaign: CampaignId) -> Result<Option<Snapshot>, StoreError> {
        let head = rev_to_sql(Self::head(&self.conn, campaign)?)?;
        self.snapshot_before(campaign, head)
    }

    fn head_revision(&self, campaign: CampaignId) -> Result<WorldRevision, StoreError> {
        Self::head(&self.conn, campaign)
    }

    fn latest_upgrade(&self, campaign: CampaignId) -> Result<Option<Upgrade>, StoreError> {
        self.conn
            .query_row(
                "SELECT from_ruleset, from_content, to_ruleset, to_content,
                        revision, state_json, state_hash
                 FROM upgrades WHERE campaign_id = ?1 ORDER BY id DESC LIMIT 1",
                params![campaign.0],
                |r| {
                    Ok((
                        Version {
                            ruleset: r.get(0)?,
                            content: r.get(1)?,
                        },
                        Version {
                            ruleset: r.get(2)?,
                            content: r.get(3)?,
                        },
                        r.get::<_, i64>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()
            .map_err(backend)?
            .map(|(from, to, revision, state_json, hash)| {
                Ok(Upgrade {
                    from,
                    to,
                    state: Snapshot {
                        revision: rev_from_sql(revision)?,
                        state_json,
                        state_hash: hash_from_sql(hash)?,
                    },
                })
            })
            .transpose()
    }

    fn record_upgrade(
        &mut self,
        campaign: CampaignId,
        upgrade: &Upgrade,
    ) -> Result<(), StoreError> {
        // VACUUM cannot run inside a transaction, so the backup comes first.
        self.back_up(&format!(
            "r{}-{}",
            upgrade.from.ruleset, upgrade.from.content
        ))?;
        let state = &upgrade.state;
        let revision = rev_to_sql(state.revision)?;
        let hash = state.state_hash.to_string();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(backend)?;
        let head = Self::head(&tx, campaign)?;
        if head != state.revision {
            return Err(StoreError::Conflict {
                expected: state.revision,
                found: head,
            });
        }
        tx.execute(
            "INSERT INTO upgrades (campaign_id, revision, from_ruleset, from_content,
                                   to_ruleset, to_content, state_json, state_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                campaign.0,
                revision,
                upgrade.from.ruleset,
                upgrade.from.content,
                upgrade.to.ruleset,
                upgrade.to.content,
                state.state_json,
                hash
            ],
        )
        .map_err(backend)?;
        // Snapshots of the old version cannot be read any more; the backup
        // has them.
        tx.execute(
            "DELETE FROM snapshots WHERE campaign_id = ?1",
            params![campaign.0],
        )
        .map_err(backend)?;
        tx.execute(
            "INSERT INTO snapshots (campaign_id, revision, state_json, state_hash)
             VALUES (?1, ?2, ?3, ?4)",
            params![campaign.0, revision, state.state_json, hash],
        )
        .map_err(backend)?;
        tx.commit().map_err(backend)
    }

    fn record_request(
        &mut self,
        campaign: CampaignId,
        record: &RequestRecord,
    ) -> Result<(), StoreError> {
        write_request(&self.conn, campaign, record)
    }

    fn request_count(&self, campaign: CampaignId) -> Result<u64, StoreError> {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM narrative_requests WHERE campaign_id = ?1",
                params![campaign.0],
                |r| r.get(0),
            )
            .map_err(backend)?;
        u64::try_from(n).map_err(|_| StoreError::Corrupt("count".into()))
    }

    fn request(
        &self,
        campaign: CampaignId,
        id: &RequestId,
    ) -> Result<Option<RequestRecord>, StoreError> {
        type Row = (
            i64,
            String,
            String,
            Option<String>,
            String,
            u32,
            Option<u32>,
            Option<u32>,
            Option<String>,
        );
        let row: Option<Row> = self
            .conn
            .query_row(
                "SELECT base_revision, purpose, status, model, prompt_version, schema_version,
                        input_tokens, output_tokens, detail
                 FROM narrative_requests WHERE campaign_id = ?1 AND request_id = ?2",
                params![campaign.0, id.as_str()],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                },
            )
            .optional()
            .map_err(backend)?;
        row.map(|(base, purpose, status, model, pv, sv, it, ot, detail)| {
            Ok(RequestRecord {
                request_id: id.clone(),
                base_revision: rev_from_sql(base)?,
                purpose,
                status: RequestStatus::parse(&status)
                    .ok_or_else(|| StoreError::Corrupt(format!("status {status}")))?,
                model,
                prompt_version: pv,
                schema_version: sv,
                usage: it.zip(ot).map(|(input_tokens, output_tokens)| Usage {
                    input_tokens,
                    output_tokens,
                }),
                detail,
            })
        })
        .transpose()
    }
}
