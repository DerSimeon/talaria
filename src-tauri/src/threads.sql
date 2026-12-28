-- Migration 3: several accounts, conversations and cheaper syncs.
-- Mail is only a copy of the server's. It is downloaded again, this time sorted into conversations.
DELETE FROM messages;
UPDATE folders SET uid_validity = NULL, uid_next = NULL, mod_seq = NULL;
-- uid_next, mod_seq and hidden describe the folder when it was last completely in the cache.
-- hidden: messages marked as deleted, which exist on the server but are never stored.
ALTER TABLE folders ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;

-- Position in the palette, see app.css. Stored so that removing an account never recolours another.
ALTER TABLE accounts ADD COLUMN color INTEGER NOT NULL DEFAULT 0;
UPDATE accounts SET color = (SELECT count(*) FROM accounts b WHERE b.id < accounts.id) % 6;

-- Rebuilt with an index for the first letters of words, because search runs while typing.
DROP TRIGGER messages_unindex;
DROP TABLE search;
CREATE VIRTUAL TABLE search USING fts5 (
  subject, sender, recipients, body,
  content = '', contentless_delete = 1, prefix = '1 2 3', tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER messages_unindex AFTER DELETE ON messages BEGIN
  DELETE FROM search WHERE rowid = old.id;
END;

CREATE TABLE threads (
  id         INTEGER PRIMARY KEY,
  account_id INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE
) STRICT;
CREATE INDEX threads_by_account ON threads (account_id);

-- Every Message-ID seen, whether the message itself is here or was only mentioned by another.
CREATE TABLE thread_refs (
  account_id INTEGER NOT NULL,
  ref        TEXT NOT NULL,
  thread     INTEGER NOT NULL REFERENCES threads ON DELETE CASCADE,
  PRIMARY KEY (account_id, ref)
) STRICT, WITHOUT ROWID;
CREATE INDEX thread_refs_by_thread ON thread_refs (thread);

ALTER TABLE messages ADD COLUMN thread INTEGER NOT NULL DEFAULT 0;
CREATE INDEX messages_by_thread ON messages (thread);
DROP INDEX messages_by_date;
CREATE INDEX messages_by_date ON messages (folder_id, date DESC, uid DESC, thread);
