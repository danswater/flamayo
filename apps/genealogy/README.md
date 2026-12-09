# genealogy

A small server-rendered web app for recording people (list, view, create, edit, delete).
Rust: Axum 0.8, Askama templates, SQLite via sqlx 0.9, vendored htmx 2.0.11.

## Run

```sh
cargo run            # or: npx nx run genealogy:dev
```

Then open http://localhost:3000. The SQLite file and its schema are created on startup.

| Variable       | Default                          | Meaning                          |
|----------------|----------------------------------|----------------------------------|
| `DATABASE_URL` | `sqlite://genealogy.db?mode=rwc` | SQLite database (relative to cwd) |
| `PORT`         | `3000`                           | HTTP port                        |
| `RUST_LOG`     | `info,tower_http=info`           | Log filter                       |

## Test and lint

```sh
cargo test                                   # or: npx nx run genealogy:test
cargo clippy --all-targets -- -D warnings    # or: npx nx run genealogy:lint
cargo build --release                        # or: npx nx run genealogy:build
```

Tests use an in-memory SQLite database; no setup needed.

## Dates

Birth and death dates accept `YYYY`, `YYYY-MM` or `YYYY-MM-DD` (year 0001–9999) and are
shown as entered. A partial date covers its whole year or month: it is "in the future" only if
its first day is after today (UTC), and a death date is rejected only if its last day is before
the birth date's first day.
