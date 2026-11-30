//! The audit log: one row per administrative action.
//!
//! Every state-changing admin RPC writes an [`Audit`] entry in the same
//! transaction as the change, so the log can never disagree with what
//! happened. Entries record who acted, on what, why, and (where it is
//! meaningful) the state before and after as JSON.
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{PgExecutor, Postgres, QueryBuilder};
use tokuly_core::{db, prelude::*};
use tokuly_proto::admin::AuditEntry;

use crate::{Admin, cases::CaseRow, staff::Staff};

/// An audit entry under construction: `Audit::by(&staff, "user.suspended").user(id).reason(..).record(&mut *tx)`.
#[derive(Debug)]
pub(crate) struct Audit {
    actor_id: Option<Uuid>,
    ip: String,
    action: &'static str,
    target_type: &'static str,
    target_id: String,
    target_user_id: Option<Uuid>,
    /// `(SubjectType as i32, id)` of the anonymous post the entry is about,
    /// whose author `target_user_id` is.
    hidden_subject: Option<(i32, Uuid)>,
    reason: String,
    before: Option<Value>,
    after: Option<Value>,
}

impl Audit {
    /// An action performed by a staff member.
    pub fn by(staff: &Staff, action: &'static str) -> Self {
        Self::new(Some(staff.id), staff.ip.clone(), action)
    }

    /// An action the system performed on its own (expired suspensions,
    /// bootstrap configuration).
    pub fn system(action: &'static str) -> Self {
        Self::new(None, String::new(), action)
    }

    fn new(actor_id: Option<Uuid>, ip: String, action: &'static str) -> Self {
        Self {
            actor_id,
            ip,
            action,
            target_type: "",
            target_id: String::new(),
            target_user_id: None,
            hidden_subject: None,
            reason: String::new(),
            before: None,
            after: None,
        }
    }

    /// The action targets an account.
    pub fn user(mut self, user_id: Uuid) -> Self {
        self.target_type = "user";
        self.target_id = user_id.to_string();
        self.target_user_id = Some(user_id);
        self
    }

    /// The action targets a moderation case (and the owner of its content).
    pub fn case(mut self, case: &CaseRow) -> Self {
        self.target_type = "case";
        self.target_id = case.id.to_string();
        self.target_user_id = case.subject_owner_id;
        self.for_case(Some(case))
    }

    /// The action targets a piece of content owned by `owner`, who is its
    /// hidden author when `owner_hidden`.
    pub fn subject(mut self, subject_type: i32, subject_id: Uuid, owner: Option<Uuid>, owner_hidden: bool) -> Self {
        self.target_type = "subject";
        self.target_id = format!("{subject_type}:{subject_id}");
        self.target_user_id = owner;
        self.hidden_subject = owner_hidden.then_some((subject_type, subject_id));
        self
    }

    /// The action is the outcome of `case`: when its content hides its
    /// author, the entry is marked as being about them.
    pub fn for_case(mut self, case: Option<&CaseRow>) -> Self {
        if let Some(case) = case.filter(|case| case.owner_hidden) {
            self.hidden_subject = Some((case.subject_type, case.subject_id));
        }
        self
    }

    /// The first-admin bootstrap for the configured `address`, which
    /// promoted `user_id`.
    pub fn bootstrap(mut self, address: &str, user_id: Uuid) -> Self {
        self.target_type = "bootstrap";
        self.target_id = address.to_owned();
        self.target_user_id = Some(user_id);
        self
    }

    pub fn flag(mut self, name: &str) -> Self {
        self.target_type = "flag";
        self.target_id = name.to_owned();
        self
    }

    /// A server setting (`ServerSettingsService`), as `section.key`.
    pub fn setting(mut self, section: &str, key: &str) -> Self {
        self.target_type = "setting";
        self.target_id = format!("{section}.{key}");
        self
    }

    /// The dead letters (`SystemService.RedriveDeadLetters`) of consumers
    /// whose name starts with `consumer_prefix`; `*` for all of them.
    pub fn dead_letters(mut self, consumer_prefix: &str) -> Self {
        self.target_type = "dead_letters";
        self.target_id = if consumer_prefix.is_empty() { "*".to_owned() } else { consumer_prefix.to_owned() };
        self
    }

    pub fn announcement(mut self, id: Uuid) -> Self {
        self.target_type = "announcement";
        self.target_id = id.to_string();
        self
    }

    pub fn reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = reason.into();
        self
    }

    pub fn before(mut self, state: Value) -> Self {
        self.before = Some(state);
        self
    }

    pub fn after(mut self, state: Value) -> Self {
        self.after = Some(state);
        self
    }

    /// Writes the entry. Pass the open transaction of the change it describes.
    pub async fn record<'e, E: PgExecutor<'e>>(self, executor: E) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO admin_audit_log (actor_id, action, target_type, target_id, target_user_id, reason, before, after, ip, target_hidden, subject_type, subject_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(self.actor_id)
        .bind(self.action)
        .bind(self.target_type)
        .bind(self.target_id)
        .bind(self.target_user_id)
        .bind(self.reason)
        .bind(self.before)
        .bind(self.after)
        .bind(self.ip)
        .bind(self.hidden_subject.is_some())
        .bind(self.hidden_subject.map(|s| s.0))
        .bind(self.hidden_subject.map(|s| s.1))
        .execute(executor)
        .await?;
        Ok(())
    }
}

/// Filters of `SystemService.ListAuditLog`.
#[derive(Debug, Default)]
pub(crate) struct AuditFilter {
    pub actor_id: Option<Uuid>,
    /// Exact action, or a prefix when it ends with a dot (`user.`).
    pub action: String,
    pub target_type: String,
    pub target_id: String,
    pub target_user_id: Option<Uuid>,
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
}

#[derive(Debug, sqlx::FromRow)]
pub(crate) struct AuditRow {
    pub id: Uuid,
    pub actor_id: Option<Uuid>,
    pub action: String,
    pub target_type: String,
    pub target_id: String,
    pub target_user_id: Option<Uuid>,
    pub target_hidden: bool,
    pub reason: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
    pub ip: String,
    pub created_at: DateTime<Utc>,
}

impl AuditFilter {
    /// Whether the filter asks for the history of one account, where an
    /// entry about an anonymous post would say whose post it was.
    fn names_account(&self, row: &AuditRow) -> bool {
        self.target_user_id.is_some() || (!self.target_id.is_empty() && row.target_type == "user")
    }
}

/// The snapshot of an entry about an anonymous post, without what could be
/// matched against its author's account (the suspension's ID and expiry)
/// or say more than the entry shows (the note).
fn scrubbed(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        for key in ["suspension_id", "replaced_suspension_id", "expires_at", "note"] {
            object.remove(key);
        }
    }
    value
}

impl Admin {
    /// One page of the audit log, newest first.
    pub(crate) async fn list_audit(&self, filter: &AuditFilter, page: &Page) -> AppResult<Vec<AuditRow>> {
        let mut query: QueryBuilder<Postgres> = QueryBuilder::new(
            "SELECT id, actor_id, action, target_type, target_id, target_user_id, target_hidden, reason, before, after, ip, created_at
             FROM admin_audit_log WHERE true",
        );
        if let Some(actor_id) = filter.actor_id {
            query.push(" AND actor_id = ").push_bind(actor_id);
        }
        if let Some(prefix) = filter.action.strip_suffix('.') {
            query.push(" AND action LIKE ").push_bind(format!("{}.%", db::like_literal(prefix)));
        } else if !filter.action.is_empty() {
            query.push(" AND action = ").push_bind(filter.action.clone());
        }
        if !filter.target_type.is_empty() {
            query.push(" AND target_type = ").push_bind(filter.target_type.clone());
        }
        if !filter.target_id.is_empty() {
            query.push(" AND target_id = ").push_bind(filter.target_id.clone());
        }
        if let Some(user_id) = filter.target_user_id {
            query.push(" AND target_user_id = ").push_bind(user_id);
        }
        if let Some(since) = filter.since {
            query.push(" AND created_at >= ").push_bind(since);
        }
        if let Some(until) = filter.until {
            query.push(" AND created_at < ").push_bind(until);
        }
        if let Some(after) = page.decode::<Uuid>()? {
            query.push(" AND id < ").push_bind(after);
        }
        query.push(" ORDER BY id DESC LIMIT ").push_bind(page.fetch());
        Ok(query.build_query_as().fetch_all(&self.core.db).await?)
    }

    /// Audit rows as API messages, with the people involved resolved. An
    /// entry about an anonymous post never names its author (`GetCase` is
    /// the one place that does, `owners.rs`), and does not come at all when
    /// `filter` asks for one account's history (the same rule as the
    /// moderation log, `actions.rs`).
    pub(crate) async fn audit_entries(&self, filter: &AuditFilter, rows: Vec<AuditRow>) -> AppResult<Vec<AuditEntry>> {
        let shown: Vec<(AuditRow, bool)> = rows
            .into_iter()
            .filter(|row| !(row.target_hidden && filter.names_account(row)))
            .map(|row| {
                let withheld = row.target_hidden;
                (row, withheld)
            })
            .collect();
        let ids: Vec<Uuid> = shown
            .iter()
            .flat_map(|(r, withheld)| [r.actor_id, r.target_user_id.filter(|_| !withheld)])
            .flatten()
            .collect();
        let people = tokuly_identity::summaries(&self.core, &ids).await?;
        let json = |value: Option<Value>, withheld: bool| {
            value.map(|v| if withheld { scrubbed(v) } else { v }.to_string()).unwrap_or_default()
        };
        Ok(shown
            .into_iter()
            .map(|(row, withheld)| AuditEntry {
                id: row.id.to_string(),
                actor: row.actor_id.and_then(|id| people.get(&id).cloned()).into(),
                action: row.action,
                target_id: if withheld && row.target_type == "user" { String::new() } else { row.target_id },
                target_type: row.target_type,
                target_user: row.target_user_id.filter(|_| !withheld).and_then(|id| people.get(&id).cloned()).into(),
                target_withheld: withheld,
                reason: if withheld { String::new() } else { row.reason },
                before_json: json(row.before, withheld),
                after_json: json(row.after, withheld),
                ip: row.ip,
                created_at: ts(if withheld { crate::day_of(row.created_at) } else { row.created_at }),
                ..Default::default()
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_fill_the_right_columns() {
        let staff = Staff { id: Uuid::now_v7(), is_admin: true, ip: "203.0.113.9".into() };
        let user = Uuid::now_v7();
        let entry = Audit::by(&staff, "user.suspended").user(user).reason("spam");
        assert_eq!((entry.target_type, entry.target_user_id, entry.actor_id), ("user", Some(user), Some(staff.id)));
        assert_eq!(entry.ip, "203.0.113.9");

        let subject = Uuid::now_v7();
        let entry = Audit::system("content.removed").subject(5, subject, None, false);
        assert_eq!(entry.target_id, format!("5:{subject}"));
        assert!(entry.actor_id.is_none() && entry.target_user_id.is_none());

        let entry = Audit::by(&staff, "flag.updated").flag("new_map");
        assert_eq!((entry.target_type, entry.target_id.as_str()), ("flag", "new_map"));
    }
}
