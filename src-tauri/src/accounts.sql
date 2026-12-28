-- Migration 2: what reading and sending with one account needs.
ALTER TABLE accounts ADD COLUMN from_name TEXT NOT NULL DEFAULT '';
-- Random name of the account's entry in the credential store. The secret itself is never here.
ALTER TABLE accounts ADD COLUMN secret TEXT NOT NULL DEFAULT '';
ALTER TABLE folders ADD COLUMN name TEXT NOT NULL DEFAULT '';
ALTER TABLE messages ADD COLUMN to_text TEXT NOT NULL DEFAULT '';
CREATE INDEX messages_flagged ON messages (date DESC) WHERE flagged = 1;
CREATE INDEX messages_unseen ON messages (folder_id) WHERE seen = 0;

-- sending:   nothing irreversible has happened, so it is safe to try again.
-- data:      the message text may be on its way to the server.
-- uncertain: the connection dropped in 'data'. Only the user decides what happens next.
-- failed:    not sent.   sent: accepted, but the copy in Sent is still to be saved.
CREATE TABLE outbox (
  id         INTEGER PRIMARY KEY,
  account_id INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
  state      TEXT NOT NULL CHECK (state IN ('sending', 'data', 'uncertain', 'failed', 'sent')),
  message_id TEXT NOT NULL,
  draft      TEXT NOT NULL,
  raw        BLOB NOT NULL,
  error      TEXT NOT NULL DEFAULT '',
  created    INTEGER NOT NULL
) STRICT;

CREATE TABLE image_senders (addr TEXT PRIMARY KEY) STRICT;
