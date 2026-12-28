use std::path::Path;

use rusqlite::Connection;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Applied in order; `user_version` records how many have run. Never edit one that has shipped.
const MIGRATIONS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("accounts.sql"),
    include_str!("threads.sql"),
    include_str!("kinds.sql"),
    include_str!("writing.sql"),
];

pub fn open(path: &Path) -> Result<Connection> {
    let mut conn = Connection::open(path)?;
    // synchronous stays at FULL: with NORMAL a power cut can undo the last commits, and an outbox
    // row that forgets it was sent would be sent twice.
    conn.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;",
    )?;
    migrate(&mut conn, MIGRATIONS)?;
    Ok(conn)
}

/// A second connection that can only read, so that the interface never waits for a sync to write.
pub fn open_reader(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    // A search for a common word looks up every message. SQLite's usual 2 MB would read the same
    // pages from the file again and again.
    conn.execute_batch(
        "PRAGMA query_only = ON; PRAGMA busy_timeout = 5000; PRAGMA cache_size = -32768;",
    )?;
    Ok(conn)
}

fn migrate(conn: &mut Connection, migrations: &[&str]) -> Result<()> {
    let done = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize;
    if done > migrations.len() {
        return Err("this database was created by a newer version of Talaria".into());
    }
    for (i, sql) in migrations.iter().enumerate().skip(done) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", i as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCOUNT: &str = "INSERT INTO accounts (id, name, email, auth, in_protocol, in_host, in_port, in_tls, in_user, out_host, out_port, out_tls, out_user)
        VALUES (1, 'Test', 'a@example.test', 'password', 'imap', 'localhost', 993, 'implicit', 'a', 'localhost', 465, 'implicit', 'a')";

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn data_survives_reopening_and_migrations_run_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        open(&path).unwrap().execute(ACCOUNT, []).unwrap();
        let conn = open(&path).unwrap();
        assert_eq!(count(&conn, "SELECT count(*) FROM accounts"), 1);
        assert_eq!(count(&conn, "PRAGMA user_version"), MIGRATIONS.len() as i64);
        assert_eq!(count(&conn, "PRAGMA foreign_keys"), 1);
    }

    #[test]
    fn a_failed_migration_changes_nothing() {
        let mut conn = Connection::open_in_memory().unwrap();
        let bad = ["CREATE TABLE a (x)", "CREATE TABLE b (x); nonsense"];
        assert!(migrate(&mut conn, &bad).is_err());
        assert_eq!(count(&conn, "PRAGMA user_version"), 1);
        assert_eq!(
            count(&conn, "SELECT count(*) FROM sqlite_schema WHERE name = 'b'"),
            0
        );
        assert!(
            migrate(&mut conn, &[]).is_err(),
            "a newer database must be refused"
        );
    }

    #[test]
    fn deleting_an_account_removes_its_mail_and_search_entries() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&dir.path().join("t.db")).unwrap();
        conn.execute_batch(&format!(
            "{ACCOUNT};
             INSERT INTO folders (id, account_id, path, role) VALUES (1, 1, 'INBOX', 'inbox');
             INSERT INTO messages (id, folder_id, uid, subject, date) VALUES (7, 1, 1, 'Café menu', 0);
             INSERT INTO sources VALUES (7, x'00');
             INSERT INTO search (rowid, subject, sender, recipients, body) VALUES (7, 'Café menu', '', '', 'soup');"
        ))
        .unwrap();
        let hits = "SELECT count(*) FROM search WHERE search MATCH 'cafe soup'";
        assert_eq!(count(&conn, hits), 1);
        conn.execute("DELETE FROM accounts", []).unwrap();
        assert_eq!(count(&conn, hits), 0);
        assert_eq!(count(&conn, "SELECT count(*) FROM sources"), 0);
    }

    #[test]
    fn plaintext_connections_cannot_be_stored() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&dir.path().join("t.db")).unwrap();
        assert!(
            conn.execute(&ACCOUNT.replacen("'implicit'", "'none'", 1), [])
                .is_err()
        );
    }

    #[test]
    fn unsent_mail_survives_the_new_outbox() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let mut old = Connection::open(&path).unwrap();
        old.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        migrate(&mut old, &MIGRATIONS[..4]).unwrap();
        old.execute_batch(ACCOUNT).unwrap();
        for state in ["failed", "uncertain", "data"] {
            old.execute(
                "INSERT INTO outbox (account_id, state, message_id, draft, raw, created) VALUES (1, ?1, 'm', ?2, x'41', 5)",
                [state, r#"{"account":1,"to":"b@example.test","cc":"","bcc":"","subject":"S","body":"text","reply_to":null}"#],
            )
            .unwrap();
        }
        drop(old);
        let new = open(&path).unwrap();
        crate::store::recover_outbox(&new).unwrap();
        let states: Vec<_> = crate::store::outbox(&new)
            .unwrap()
            .into_iter()
            .map(|w| w.state)
            .collect();
        assert_eq!(states, ["failed", "uncertain", "uncertain"]);
        let d = crate::store::draft(&new, 1).unwrap();
        assert_eq!((d.body.as_str(), d.rich), ("text", false));
    }
}
