//! Local spending guard (ADR 0002 §7, docs/OPENAI.md).
//!
//! Before a call is sent its estimated maximum cost is reserved in the
//! `budget_ledger` table; afterwards the reservation is settled with the
//! reported usage, or released when the provider answered with an error and
//! generated nothing. A call whose outcome is unknown (timeout, cancel,
//! dropped connection) stays reserved. A reservation that would take the
//! session or campaign total over its cap is refused with
//! [`ProviderError::BudgetExceeded`] and nothing is sent; the player may
//! approve a raise for the rest of the session.
//!
//! Amounts are integer micro-dollars. This is a local soft guard: provider
//! billing may differ and it is not a provider-side limit.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use dungeon404_application::CampaignId;
use dungeon404_domain::RequestId;
use dungeon404_narrative::ProviderError;
use rusqlite::{Connection, TransactionBehavior, params};

/// Ledger table; also created by the journal's schema migration 2.
pub(crate) const BUDGET_DDL: &str = r"
CREATE TABLE IF NOT EXISTS budget_ledger (
    id              INTEGER PRIMARY KEY,
    campaign_id     INTEGER NOT NULL,
    session_id      TEXT NOT NULL,
    request_id      TEXT NOT NULL,
    model           TEXT NOT NULL,
    reserved_micros INTEGER NOT NULL CHECK (reserved_micros >= 0),
    actual_micros   INTEGER CHECK (actual_micros >= 0),
    status          TEXT NOT NULL CHECK (status IN ('reserved', 'settled', 'released'))
);
CREATE INDEX IF NOT EXISTS budget_ledger_campaign ON budget_ledger (campaign_id, session_id);
";

/// What a row counts against the caps.
const CHARGED: &str = "CASE status WHEN 'settled' THEN actual_micros \
                       WHEN 'reserved' THEN reserved_micros ELSE 0 END";

/// USD per million tokens for one model (configuration, not domain).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelPrice {
    pub input_usd_per_million: f64,
    pub output_usd_per_million: f64,
}

impl ModelPrice {
    /// Cost in micro-dollars, rounded up. One USD per million tokens is
    /// exactly one micro-dollar per token.
    pub fn cost_micros(&self, input_tokens: u64, output_tokens: u64) -> u64 {
        let cost = input_tokens as f64 * self.input_usd_per_million
            + output_tokens as f64 * self.output_usd_per_million;
        // Prices are validated finite and non-negative; the cast saturates.
        cost.ceil() as u64
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pricing {
    models: BTreeMap<String, ModelPrice>,
}

impl Pricing {
    pub fn new(models: BTreeMap<String, ModelPrice>) -> Self {
        Self { models }
    }

    pub fn price(&self, model: &str) -> Option<ModelPrice> {
        self.models.get(model).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub session_micros: u64,
    pub campaign_micros: u64,
}

impl Caps {
    pub fn from_usd(session: f64, campaign: f64) -> Self {
        Self {
            session_micros: usd_to_micros(session),
            campaign_micros: usd_to_micros(campaign),
        }
    }
}

fn usd_to_micros(usd: f64) -> u64 {
    (usd * 1_000_000.0).round() as u64
}

/// Spending so far, in micro-dollars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spend {
    pub session: u64,
    pub campaign: u64,
    /// Part of the totals still reserved: calls in flight or with unknown cost.
    pub reserved: u64,
    pub caps: Caps,
}

/// A reserved amount, to settle or release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reservation(i64);

pub struct BudgetLedger {
    conn: Mutex<Connection>,
    campaign: i64,
    session: String,
    caps: Mutex<Caps>,
    /// Added to both caps by each approved raise.
    step: u64,
}

impl std::fmt::Debug for BudgetLedger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BudgetLedger")
            .field("campaign", &self.campaign)
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

fn ledger_error(e: impl std::fmt::Display) -> ProviderError {
    // Not transient: never send a call that could not be reserved.
    ProviderError::InvalidRequest(format!("budget ledger: {e}"))
}

impl BudgetLedger {
    /// Open the ledger in the journal database at `path` (already migrated
    /// by `SqliteJournal::open`). A new session starts now.
    pub fn open(path: &Path, campaign: CampaignId, caps: Caps) -> Result<Self, ProviderError> {
        let conn = Connection::open(path).map_err(ledger_error)?;
        Self::init(conn, campaign, caps)
    }

    /// A throwaway ledger for tests and the paid smoke test.
    pub fn in_memory(campaign: CampaignId, caps: Caps) -> Result<Self, ProviderError> {
        let conn = Connection::open_in_memory().map_err(ledger_error)?;
        Self::init(conn, campaign, caps)
    }

    fn init(conn: Connection, campaign: CampaignId, caps: Caps) -> Result<Self, ProviderError> {
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(ledger_error)?;
        conn.execute_batch(BUDGET_DDL).map_err(ledger_error)?;
        Ok(Self {
            conn: Mutex::new(conn),
            campaign: campaign.0,
            session: session_id(),
            caps: Mutex::new(caps),
            step: caps.session_micros,
        })
    }

    pub fn caps(&self) -> Caps {
        *self
            .caps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The player approved spending more: raise both caps by the session
    /// cap. Lasts for this session only.
    pub fn approve_raise(&self) -> Caps {
        let mut caps = self
            .caps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        caps.session_micros = caps.session_micros.saturating_add(self.step);
        caps.campaign_micros = caps.campaign_micros.saturating_add(self.step);
        tracing::info!(
            session_cap_usd = crate::openai::micros_to_usd(caps.session_micros),
            campaign_cap_usd = crate::openai::micros_to_usd(caps.campaign_micros),
            "budget raise approved"
        );
        *caps
    }

    pub fn spend(&self) -> Result<Spend, ProviderError> {
        let conn = self
            .conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (session, campaign) = totals(&conn, self.campaign, &self.session)?;
        let reserved: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(reserved_micros), 0) FROM budget_ledger \
                 WHERE campaign_id = ?1 AND status = 'reserved'",
                params![self.campaign],
                |r| r.get(0),
            )
            .map_err(ledger_error)?;
        Ok(Spend {
            session,
            campaign,
            reserved: reserved.max(0) as u64,
            caps: self.caps(),
        })
    }

    /// Reserve `estimate` for a call, or refuse if a cap would be exceeded.
    pub fn reserve(
        &self,
        request: &RequestId,
        model: &str,
        estimate: u64,
    ) -> Result<Reservation, ProviderError> {
        let caps = self.caps();
        let mut conn = self
            .conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(ledger_error)?;
        let (session, campaign) = totals(&tx, self.campaign, &self.session)?;
        if session.saturating_add(estimate) > caps.session_micros
            || campaign.saturating_add(estimate) > caps.campaign_micros
        {
            tracing::warn!(
                request = %request,
                estimate_usd = crate::openai::micros_to_usd(estimate),
                session_usd = crate::openai::micros_to_usd(session),
                campaign_usd = crate::openai::micros_to_usd(campaign),
                "budget cap reached; call not sent"
            );
            return Err(ProviderError::BudgetExceeded);
        }
        tx.execute(
            "INSERT INTO budget_ledger \
             (campaign_id, session_id, request_id, model, reserved_micros, status) \
             VALUES (?1, ?2, ?3, ?4, ?5, 'reserved')",
            params![
                self.campaign,
                self.session,
                request.as_str(),
                model,
                to_sql(estimate)
            ],
        )
        .map_err(ledger_error)?;
        let id = tx.last_insert_rowid();
        tx.commit().map_err(ledger_error)?;
        Ok(Reservation(id))
    }

    /// Replace a reservation with the actual cost.
    pub fn settle(&self, reservation: Reservation, actual: u64) -> Result<(), ProviderError> {
        self.update(
            "UPDATE budget_ledger SET status = 'settled', actual_micros = ?2 WHERE id = ?1",
            reservation,
            Some(actual),
        )
    }

    /// The call cost nothing (the provider refused it before generating).
    pub fn release(&self, reservation: Reservation) -> Result<(), ProviderError> {
        self.update(
            "UPDATE budget_ledger SET status = 'released', actual_micros = 0 WHERE id = ?1",
            reservation,
            None,
        )
    }

    fn update(
        &self,
        sql: &str,
        reservation: Reservation,
        actual: Option<u64>,
    ) -> Result<(), ProviderError> {
        let conn = self
            .conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let changed = match actual {
            Some(a) => conn.execute(sql, params![reservation.0, to_sql(a)]),
            None => conn.execute(sql, params![reservation.0]),
        }
        .map_err(ledger_error)?;
        if changed == 1 {
            Ok(())
        } else {
            Err(ledger_error("unknown reservation"))
        }
    }
}

fn to_sql(micros: u64) -> i64 {
    i64::try_from(micros).unwrap_or(i64::MAX)
}

fn totals(conn: &Connection, campaign: i64, session: &str) -> Result<(u64, u64), ProviderError> {
    let sql = format!(
        "SELECT COALESCE(SUM(CASE WHEN session_id = ?2 THEN {CHARGED} ELSE 0 END), 0), \
                COALESCE(SUM({CHARGED}), 0) \
         FROM budget_ledger WHERE campaign_id = ?1"
    );
    let (s, c): (i64, i64) = conn
        .query_row(&sql, params![campaign, session], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(ledger_error)?;
    Ok((s.max(0) as u64, c.max(0) as u64))
}

/// A practically unique id for this process's session.
fn session_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    if let Ok(t) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        h.write_u128(t.as_nanos());
    }
    format!("s{:016x}", h.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rid(s: &str) -> RequestId {
        RequestId::parse(s).expect("id")
    }

    fn ledger(session: u64, campaign: u64) -> BudgetLedger {
        BudgetLedger::in_memory(
            CampaignId(1),
            Caps {
                session_micros: session,
                campaign_micros: campaign,
            },
        )
        .expect("ledger")
    }

    #[test]
    fn prices_round_up_to_micro_dollars() {
        let p = ModelPrice {
            input_usd_per_million: 2.0,
            output_usd_per_million: 10.0,
        };
        assert_eq!(p.cost_micros(4000, 600), 14_000);
        let cheap = ModelPrice {
            input_usd_per_million: 0.1,
            output_usd_per_million: 0.5,
        };
        assert_eq!(cheap.cost_micros(1, 1), 1);
        assert_eq!(Caps::from_usd(2.0, 10.0).campaign_micros, 10_000_000);
    }

    #[test]
    fn reserve_settle_release_and_caps() {
        let l = ledger(100, 150);
        let a = l.reserve(&rid("a"), "m", 60).expect("fits");
        assert_eq!(l.spend().expect("spend").session, 60);
        // 60 reserved + 50 > 100.
        assert_eq!(
            l.reserve(&rid("b"), "m", 50),
            Err(ProviderError::BudgetExceeded)
        );
        l.settle(a, 20).expect("settle");
        let b = l.reserve(&rid("b"), "m", 50).expect("fits after settling");
        l.release(b).expect("release");
        let s = l.spend().expect("spend");
        assert_eq!((s.session, s.campaign, s.reserved), (20, 20, 0));
        // An unresolved reservation keeps counting.
        let _uncertain = l.reserve(&rid("c"), "m", 70).expect("fits");
        assert_eq!(l.spend().expect("spend").reserved, 70);
        assert_eq!(
            l.reserve(&rid("d"), "m", 20),
            Err(ProviderError::BudgetExceeded)
        );
        // Approval raises both caps by the session cap.
        let caps = l.approve_raise();
        assert_eq!((caps.session_micros, caps.campaign_micros), (200, 250));
        l.reserve(&rid("d"), "m", 20).expect("fits after raise");
        assert!(l.settle(Reservation(999), 1).is_err());
    }

    #[test]
    fn campaign_total_spans_sessions() {
        let dir = std::env::temp_dir().join(format!("d404-budget-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("ledger.sqlite");
        let _ = std::fs::remove_file(&path);
        let caps = Caps {
            session_micros: 100,
            campaign_micros: 150,
        };
        let first = BudgetLedger::open(&path, CampaignId(7), caps).expect("open");
        let r = first.reserve(&rid("a"), "m", 90).expect("fits");
        first.settle(r, 90).expect("settle");
        drop(first);
        let second = BudgetLedger::open(&path, CampaignId(7), caps).expect("reopen");
        let s = second.spend().expect("spend");
        assert_eq!((s.session, s.campaign), (0, 90));
        // Session has room, campaign does not.
        assert_eq!(
            second.reserve(&rid("b"), "m", 70),
            Err(ProviderError::BudgetExceeded)
        );
        // Another campaign is unaffected.
        let other = BudgetLedger::open(&path, CampaignId(8), caps).expect("other");
        other.reserve(&rid("b"), "m", 70).expect("fits");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
