CREATE TABLE profiles(id TEXT PRIMARY KEY, name TEXT NOT NULL, game TEXT NOT NULL, version TEXT NOT NULL);
CREATE TABLE profile_mods(
    profile_id TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    mod_id TEXT NOT NULL, name TEXT, version TEXT NOT NULL,
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)), sha256 TEXT NOT NULL,
    PRIMARY KEY(profile_id,mod_id)
);
CREATE TABLE dependencies(
    profile_id TEXT NOT NULL, mod_id TEXT NOT NULL, required_id TEXT NOT NULL, minimum_version TEXT,
    PRIMARY KEY(profile_id,mod_id,required_id),
    FOREIGN KEY(profile_id,mod_id) REFERENCES profile_mods(profile_id,mod_id) ON DELETE CASCADE
);
CREATE TABLE catalog(id INTEGER PRIMARY KEY, name TEXT, author TEXT, metadata TEXT NOT NULL);
CREATE INDEX catalog_name ON catalog(name COLLATE NOCASE);
CREATE TABLE history(id INTEGER PRIMARY KEY, created_us INTEGER, message TEXT NOT NULL, error INTEGER);
PRAGMA user_version=1;
