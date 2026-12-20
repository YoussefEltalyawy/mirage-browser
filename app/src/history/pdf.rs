//! Use the history worker so scrolling never blocks the UI thread on disk I/O.
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{now_ms, Cmd, History};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
pub(crate) struct Position {
    pub page: u32,
    pub offset: f64,
}

impl Position {
    pub fn valid(&self) -> bool {
        self.page > 0 && (0.0..=1.0).contains(&self.offset)
    }
}

// Don't store file paths or another copy of potentially sensitive URL parameters.
pub(crate) fn document_key(src: &str) -> Option<[u8; 32]> {
    let mut url = url::Url::parse(src).ok()?;
    if !matches!(url.scheme(), "https" | "http" | "file") {
        return None;
    }
    url.set_fragment(None);
    Some(Sha256::digest(url.as_str().as_bytes()).into())
}

type Reply = Box<dyn FnOnce(&mut crate::host::Host, Position) + Send>;

pub(super) enum Request {
    Save { profile: String, document: [u8; 32], position: Position },
    Load { profile: String, document: [u8; 32], reply: Reply },
}

impl History {
    pub(crate) fn save_pdf_position(&self, profile: String, document: [u8; 32], position: Position) {
        let _ = self.tx.send(Cmd::Pdf(Request::Save { profile, document, position }));
    }

    pub(crate) fn load_pdf_position(&self, profile: String, document: [u8; 32], reply: Reply) {
        let _ = self.tx.send(Cmd::Pdf(Request::Load { profile, document, reply }));
    }
}

fn lookup(conn: &Connection, profile: &str, document: [u8; 32]) -> rusqlite::Result<Option<Position>> {
    conn.query_row(
        "SELECT page, offset FROM pdf_positions WHERE profile = ?1 AND document = ?2",
        params![profile, document],
        |row| Ok(Position { page: row.get(0)?, offset: row.get(1)? }),
    ).optional()
}

impl Request {
    pub(super) fn run(self, conn: &Connection) -> rusqlite::Result<()> {
        match self {
            Self::Save { profile, document, position } => {
                if position.valid() {
                    conn.execute(
                        "INSERT OR REPLACE INTO pdf_positions(profile, document, page, offset, time)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![profile, document, position.page, position.offset, now_ms()],
                    )?;
                }
            }
            Self::Load { profile, document, reply } => {
                if let Some(position) = lookup(conn, &profile, document)?.filter(Position::valid) {
                    crate::host::post(move |host| reply(host, position));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Database;

    #[test]
    fn position_follows_document_and_profile_and_history_cleanup() {
        let mut db = Database::open(std::path::Path::new(":memory:")).unwrap();
        let src = "https://example.org/view.pdf?id=2";
        let document = document_key(src).unwrap();
        assert_eq!(document_key(&format!("{src}#page=5")), Some(document));
        assert_ne!(document_key("https://example.org/view.pdf?id=3"), Some(document));
        assert!(document_key("file:///C:/report.pdf").is_some());
        assert!(document_key("data:application/pdf,x").is_none());
        let position = Position { page: 12, offset: 0.36 };
        for profile in ["", "work"] {
            for pos in [position, Position { page: 0, offset: 0.0 }, Position { page: 3, offset: 1.5 }] {
                Request::Save { profile: profile.into(), document, position: pos }.run(&db.conn).unwrap();
            }
        }
        db.delete("", src).unwrap();
        assert_eq!(lookup(&db.conn, "", document).unwrap(), None);
        assert_eq!(lookup(&db.conn, "work", document).unwrap(), Some(position));
        db.clear("work", Some(now_ms() + 60_000)).unwrap();
        assert_eq!(lookup(&db.conn, "work", document).unwrap(), Some(position));
        db.clear("work", None).unwrap();
        assert_eq!(lookup(&db.conn, "work", document).unwrap(), None);
    }
}
