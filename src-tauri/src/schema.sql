-- Migration 1. Passwords and tokens never belong here: see creds.rs.
CREATE TABLE accounts (
  id           INTEGER PRIMARY KEY,
  name         TEXT NOT NULL,
  email        TEXT NOT NULL,
  auth         TEXT NOT NULL CHECK (auth IN ('password', 'oauth')),
  in_protocol  TEXT NOT NULL CHECK (in_protocol IN ('imap', 'pop3')),
  in_host      TEXT NOT NULL,
  in_port      INTEGER NOT NULL CHECK (in_port BETWEEN 1 AND 65535),
  in_tls       TEXT NOT NULL CHECK (in_tls IN ('implicit', 'starttls')),
  in_user      TEXT NOT NULL,
  out_host     TEXT NOT NULL,
  out_port     INTEGER NOT NULL CHECK (out_port BETWEEN 1 AND 65535),
  out_tls      TEXT NOT NULL CHECK (out_tls IN ('implicit', 'starttls')),
  out_user     TEXT NOT NULL,
  refresh_secs INTEGER NOT NULL DEFAULT 300 CHECK (refresh_secs >= 30),
  position     INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE folders (
  id           INTEGER PRIMARY KEY,
  account_id   INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
  path         TEXT NOT NULL,
  role         TEXT CHECK (role IN ('inbox', 'drafts', 'sent', 'archive', 'trash', 'junk')),
  uid_validity INTEGER,
  uid_next     INTEGER,
  mod_seq      INTEGER,
  UNIQUE (account_id, path)
) STRICT;

CREATE TABLE messages (
  id           INTEGER PRIMARY KEY,
  folder_id    INTEGER NOT NULL REFERENCES folders ON DELETE CASCADE,
  uid          INTEGER NOT NULL,
  message_id   TEXT,
  subject      TEXT NOT NULL DEFAULT '',
  from_name    TEXT NOT NULL DEFAULT '',
  from_addr    TEXT NOT NULL DEFAULT '',
  date         INTEGER NOT NULL,
  seen         INTEGER NOT NULL DEFAULT 0,
  flagged      INTEGER NOT NULL DEFAULT 0,
  answered     INTEGER NOT NULL DEFAULT 0,
  has_files    INTEGER NOT NULL DEFAULT 0,
  size         INTEGER NOT NULL DEFAULT 0,
  snippet      TEXT NOT NULL DEFAULT '',
  UNIQUE (folder_id, uid)
) STRICT;
CREATE INDEX messages_by_date ON messages (folder_id, date DESC);

-- Raw source lives apart so that scrolling the list never reads message bodies.
CREATE TABLE sources (
  message_id INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE,
  raw        BLOB NOT NULL
) STRICT;

-- Contentless: holds the word index only. rowid = messages.id; the writer inserts, the trigger deletes.
CREATE VIRTUAL TABLE search USING fts5 (
  subject, sender, recipients, body,
  content = '', contentless_delete = 1, tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER messages_unindex AFTER DELETE ON messages BEGIN
  DELETE FROM search WHERE rowid = old.id;
END;
