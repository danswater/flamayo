CREATE TABLE person (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    surname     TEXT    NOT NULL,
    given_name  TEXT    NOT NULL,
    birthdate   TEXT,
    deathdate   TEXT,
    created_at  TEXT    NOT NULL,
    updated_at  TEXT    NOT NULL
);

CREATE INDEX person_name_idx ON person (lower(surname), lower(given_name));
