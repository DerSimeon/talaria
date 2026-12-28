-- Migration 4: browser sign-in, POP3 and profiles.
-- From here on the mail of POP3 accounts may exist nowhere else. No migration may delete it.

-- Entry in providers.json when auth is 'oauth'.
ALTER TABLE accounts ADD COLUMN provider TEXT;
ALTER TABLE accounts ADD COLUMN leave_on_server INTEGER NOT NULL DEFAULT 1;

-- Everything ever downloaded over POP3. Never pruned: a forgotten entry means a second download.
CREATE TABLE pop_seen (
  account_id INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
  uidl       TEXT NOT NULL,
  PRIMARY KEY (account_id, uidl)
) STRICT, WITHOUT ROWID;
