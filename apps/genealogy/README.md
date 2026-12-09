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

## Styles

The UI uses Tailwind CSS v4 with the "Linear Light" theme (tokens in `styles/app.css`).
`static/app.css` and the Inter font `static/inter-latin-wght-normal.woff2` are **generated and
committed**, so `cargo build` and `cargo test` work without Node. Both are embedded in the binary
and served by the app (no CDN).

```sh
pnpm install          # once, from the repo root
pnpm css              # regenerate static/app.css (and copy the font) after changing styles or template classes
pnpm css:watch        # rebuild static/app.css on every change while developing
```

`npx nx run genealogy:build` and `npx nx run genealogy:dev` run `pnpm css` first. A stale
`static/app.css` only affects looks; `cargo` picks up the new file on the next build.

## Dates

Birth and death dates accept `YYYY`, `YYYY-MM` or `YYYY-MM-DD` (year 0001–9999) and are
shown as entered. A partial date covers its whole year or month: it is "in the future" only if
its first day is after today (UTC), and a death date is rejected only if its last day is before
the birth date's first day.
