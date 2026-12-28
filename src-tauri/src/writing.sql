-- Migration 5: drafts, signatures and an outbox that holds messages back for a moment.

-- Everything written and not yet sent. A row stays until its message has been accepted by the
-- server and filed, so taking a message back never has to rebuild it.
CREATE TABLE drafts (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  account_id INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
  draft      TEXT NOT NULL,
  updated    INTEGER NOT NULL,            -- milliseconds
  open       INTEGER NOT NULL DEFAULT 0,  -- in the composer
  dirty      INTEGER NOT NULL DEFAULT 1,  -- differs from the copy it replaces
  message_id TEXT NOT NULL DEFAULT '',    -- of the copy being saved on the server
  replaces   INTEGER REFERENCES messages ON DELETE SET NULL
) STRICT;

-- Attached files and pictures. The content is in the folder "files" next to the database.
CREATE TABLE files (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  draft_id INTEGER NOT NULL REFERENCES drafts ON DELETE CASCADE,
  name     TEXT NOT NULL,
  mime     TEXT NOT NULL,
  size     INTEGER NOT NULL,
  inline   INTEGER NOT NULL DEFAULT 0,
  ready    INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX files_by_draft ON files (draft_id);

-- held:      waiting for its delay to pass. Can be taken back.
-- sending:   nothing irreversible has happened, so it is safe to try again.
-- data:      the message text may be on its way to the server.
-- uncertain: the connection dropped in 'data'. Only the user decides what happens next.
-- failed:    not sent.   sent: accepted, but the copy in Sent is still to be saved.
CREATE TABLE outbox_new (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  draft_id   INTEGER NOT NULL UNIQUE REFERENCES drafts ON DELETE CASCADE,
  state      TEXT NOT NULL CHECK (state IN ('held', 'sending', 'data', 'uncertain', 'failed', 'sent')),
  message_id TEXT NOT NULL,
  raw        BLOB NOT NULL,
  error      TEXT NOT NULL DEFAULT '',
  due        INTEGER NOT NULL,            -- milliseconds
  doubt      INTEGER NOT NULL DEFAULT 0   -- an earlier attempt may have arrived
) STRICT;
INSERT INTO drafts (id, account_id, draft, updated) SELECT id, account_id, draft, created * 1000 FROM outbox;
INSERT INTO outbox_new (id, draft_id, state, message_id, raw, error, due, doubt)
  SELECT id, id, state, message_id, raw, error, created * 1000, state IN ('data', 'uncertain') FROM outbox;
DROP TABLE outbox;
ALTER TABLE outbox_new RENAME TO outbox;

CREATE TABLE signatures (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  account_id INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
  name       TEXT NOT NULL,
  html       TEXT NOT NULL,
  for_new    INTEGER NOT NULL DEFAULT 0,
  for_reply  INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;
