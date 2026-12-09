//! Route tests covering the plan's I/O & edge-case matrix.

use std::str::FromStr;

use axum::http::StatusCode;
use axum_test::{TestResponse, TestServer};
use chrono::{Datelike, Duration, Utc};
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

struct Ctx {
    server: TestServer,
    pool: SqlitePool,
}

/// An empty in-memory database with no migrations applied.
async fn memory_pool() -> SqlitePool {
    // `sqlite::memory:` is per connection: pin exactly one that is never recycled.
    SqlitePoolOptions::new()
        .max_connections(1)
        .min_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connect_with(SqliteConnectOptions::from_str("sqlite::memory:").unwrap())
        .await
        .unwrap()
}

async fn setup() -> Ctx {
    let pool = memory_pool().await;
    sqlx::migrate!().run(&pool).await.unwrap();
    let server = TestServer::new(genealogy::app(pool.clone()));
    Ctx { server, pool }
}

fn today() -> chrono::NaiveDate {
    Utc::now().date_naive()
}

fn two_days_ahead() -> String {
    (today() + Duration::days(2)).format("%Y-%m-%d").to_string()
}

type Row = (
    i64,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    String,
);

impl Ctx {
    async fn post_person(&self, path: &str, fields: &[(&str, &str)]) -> TestResponse {
        self.server.post(path).form(&fields).await
    }

    /// Create a person, splitting each well-formed `YYYY[-MM[-DD]]` (or empty) date into parts.
    async fn create(&self, surname: &str, given: &str, birth: &str, death: &str) -> TestResponse {
        let mut fields = vec![
            ("surname", surname.to_owned()),
            ("given_name", given.to_owned()),
        ];
        fields.extend(date_fields("birth", birth));
        fields.extend(date_fields("death", death));
        self.post_owned("/persons", &fields).await
    }

    /// Create a person with the birthdate given as raw Year / Month / Day parts.
    async fn create_parts(&self, year: &str, month: &str, day: &str) -> TestResponse {
        self.post_person(
            "/persons",
            &[
                ("surname", "Lamayo"),
                ("given_name", "Ana"),
                ("birth_year", year),
                ("birth_month", month),
                ("birth_day", day),
            ],
        )
        .await
    }

    async fn post_owned(&self, path: &str, fields: &[(&str, String)]) -> TestResponse {
        self.server.post(path).form(&fields).await
    }

    /// Create a person with a `gender` form value.
    async fn create_with_gender(&self, surname: &str, gender: &str) -> TestResponse {
        self.post_person(
            "/persons",
            &[
                ("surname", surname),
                ("given_name", "Ana"),
                ("gender", gender),
                ("birth_year", ""),
                ("birth_month", ""),
                ("birth_day", ""),
                ("death_year", ""),
                ("death_month", ""),
                ("death_day", ""),
            ],
        )
        .await
    }

    /// Stored gender codes, by id.
    async fn genders(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT gender FROM person ORDER BY id")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    async fn rows(&self) -> Vec<Row> {
        sqlx::query_as(
            "SELECT id, surname, given_name, birthdate, deathdate, created_at, updated_at \
             FROM person ORDER BY id",
        )
        .fetch_all(&self.pool)
        .await
        .unwrap()
    }

    async fn count(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM person")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// Create a valid person and return its id.
    async fn seed(&self, surname: &str, given: &str, birth: &str, death: &str) -> i64 {
        let res = self.create(surname, given, birth, death).await;
        assert_eq!(res.status_code(), StatusCode::SEE_OTHER, "{}", res.text());
        let loc = res.header("location").to_str().unwrap().to_owned();
        loc.trim_start_matches("/persons/").parse().unwrap()
    }
}

/// Form fields for a well-formed `YYYY[-MM[-DD]]` (or empty) date, as the form posts them.
fn date_fields(prefix: &str, date: &str) -> Vec<(&'static str, String)> {
    let mut parts = date.split('-');
    let mut next = |zero_trim: bool| {
        let p = parts.next().unwrap_or("");
        if zero_trim {
            p.trim_start_matches('0')
        } else {
            p
        }
        .to_owned()
    };
    let (y, m, d) = (next(false), next(true), next(true));
    let names: [&'static str; 3] = match prefix {
        "birth" => ["birth_year", "birth_month", "birth_day"],
        "death" => ["death_year", "death_month", "death_day"],
        _ => unreachable!(),
    };
    vec![(names[0], y), (names[1], m), (names[2], d)]
}

/// Visible text of an HTML page: tags (with their attributes) become spaces, whitespace collapsed.
fn text_of(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The part of `html` from the first `start` up to the next `end` (inclusive).
fn section<'a>(html: &'a str, start: &str, end: &str) -> &'a str {
    let from = html
        .find(start)
        .unwrap_or_else(|| panic!("{start} missing: {html}"));
    let len = html[from..]
        .find(end)
        .unwrap_or_else(|| panic!("{end} missing after {start}"));
    &html[from..from + len + end.len()]
}

/// Assert a 422 that re-renders the form with an error message on `field`.
fn assert_invalid(res: &TestResponse, field: &str) {
    assert_eq!(
        res.status_code(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        res.text()
    );
    let body = res.text();
    assert!(body.contains("<form"), "form not re-rendered: {body}");
    assert!(
        body.contains(&format!("id=\"{field}-error\"")),
        "no message on {field}: {body}"
    );
}

// ---- Create ---------------------------------------------------------------

#[tokio::test]
async fn c1_create_valid() {
    let ctx = setup().await;
    let res = ctx.create("Lamayo", "Ana", "1950-02-01", "").await;
    assert_eq!(res.status_code(), StatusCode::SEE_OTHER);
    let rows = ctx.rows().await;
    assert_eq!(rows.len(), 1);
    let (id, surname, given, birth, death, ..) = &rows[0];
    assert_eq!(res.header("location"), format!("/persons/{id}").as_str());
    assert_eq!((surname.as_str(), given.as_str()), ("Lamayo", "Ana"));
    assert_eq!(birth.as_deref(), Some("1950-02-01"));
    assert_eq!(death, &None);

    let page = ctx.server.get(&format!("/persons/{id}")).await;
    assert_eq!(page.status_code(), StatusCode::OK);
    assert!(page.text().contains("Lamayo"));
    assert!(page.text().contains("1950-02-01"));
}

#[tokio::test]
async fn c2_missing_name() {
    let ctx = setup().await;
    let res = ctx.create("   ", "Ana", "1950-02-01", "").await;
    assert_invalid(&res, "surname");
    // Entered values are kept.
    assert!(res.text().contains("value=\"Ana\""));
    let body = res.text();
    assert!(body.contains("value=\"1950\""), "{body}");
    assert!(body.contains("<option value=\"2\" selected>February</option>"));
    assert!(body.contains("<option value=\"1\" selected>1</option>"));
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn c3_name_too_long() {
    let ctx = setup().await;
    let res = ctx.create("Lamayo", &"a".repeat(101), "", "").await;
    assert_invalid(&res, "given_name");
    assert_eq!(ctx.count().await, 0);

    // Exactly 100 (multi-byte) characters is fine.
    ctx.seed("Lamayo", &"é".repeat(100), "", "").await;
    assert_eq!(ctx.count().await, 1);
}

#[tokio::test]
async fn c4_future_birthdate() {
    let ctx = setup().await;
    let res = ctx.create("Lamayo", "Ana", &two_days_ahead(), "").await;
    assert_invalid(&res, "birthdate");
    let next_year = format!("{:04}", today().year() + 1);
    let res = ctx.create("Lamayo", "Ana", &next_year, "").await;
    assert_invalid(&res, "birthdate");
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn c4c_current_year_partial() {
    let ctx = setup().await;
    let this_year = format!("{:04}", today().year());
    ctx.seed("Lamayo", "Ana", &this_year, "").await;
    assert_eq!(ctx.rows().await[0].3.as_deref(), Some(this_year.as_str()));
}

#[tokio::test]
async fn c4b_future_deathdate() {
    let ctx = setup().await;
    let res = ctx
        .create("Lamayo", "Ana", "1950-01-01", &two_days_ahead())
        .await;
    assert_invalid(&res, "deathdate");
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn c5_death_before_birth() {
    let ctx = setup().await;
    let res = ctx
        .create("Lamayo", "Ana", "1950-01-01", "1949-12-31")
        .await;
    assert_invalid(&res, "deathdate");
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn c6_same_day_dates() {
    let ctx = setup().await;
    ctx.seed("Lamayo", "Ana", "1950-01-01", "1950-01-01").await;
    assert_eq!(ctx.count().await, 1);
}

#[tokio::test]
async fn c7_empty_dates() {
    let ctx = setup().await;
    ctx.seed("Lamayo", "Ana", "", "").await;
    let rows = ctx.rows().await;
    assert_eq!((rows[0].3.clone(), rows[0].4.clone()), (None, None));
}

#[tokio::test]
async fn c8_malformed_date() {
    let ctx = setup().await;
    // Part-level equivalents of the old free-text 1950-13-40, 1950-02-30 and abc.
    for (y, m, d) in [("1950", "13", "40"), ("1950", "2", "30"), ("abc", "", "")] {
        let res = ctx.create_parts(y, m, d).await;
        assert_invalid(&res, "birthdate");
    }
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn c9_missing_form_field() {
    let ctx = setup().await;
    let res = ctx
        .post_person(
            "/persons",
            &[
                ("surname", "Lamayo"),
                ("birth_year", ""),
                ("death_year", ""),
            ],
        )
        .await;
    assert_invalid(&res, "given_name");
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn all_field_errors_shown_at_once() {
    let ctx = setup().await;
    let mut fields = vec![
        ("surname", String::new()),
        ("given_name", String::new()),
        ("birth_year", "abc".to_owned()),
    ];
    fields.extend(date_fields("death", &two_days_ahead()));
    let res = ctx.post_owned("/persons", &fields).await;
    for field in ["surname", "given_name", "birthdate", "deathdate"] {
        assert_invalid(&res, field);
    }
}

// ---- Partial dates --------------------------------------------------------

#[tokio::test]
async fn p1_year_only() {
    let ctx = setup().await;
    let id = ctx.seed("Lamayo", "Ana", "1850", "1901").await;
    let rows = ctx.rows().await;
    assert_eq!(
        (rows[0].3.as_deref(), rows[0].4.as_deref()),
        (Some("1850"), Some("1901"))
    );
    // Shown as entered, in both date cells of the show page and of the list.
    let page = ctx.server.get(&format!("/persons/{id}")).await.text();
    assert!(
        page.contains("<dd><span class=\"date\">1850</span>")
            && page.contains("<dd><span class=\"date\">1901</span>"),
        "{page}"
    );
    let list = ctx.server.get("/persons").await.text();
    assert!(
        list.contains("<td><span class=\"date\">1850</span><span class=\"chip\">year</span></td>")
            && list.contains(
                "<td class=\"max-md:hidden\"><span class=\"date\">1901</span><span class=\"chip\">year</span></td>"
            ),
        "{list}"
    );
}

#[tokio::test]
async fn p2_year_month() {
    let ctx = setup().await;
    let id = ctx.seed("Lamayo", "Ana", "1850-03", "").await;
    assert_eq!(ctx.rows().await[0].3.as_deref(), Some("1850-03"));
    let page = ctx.server.get(&format!("/persons/{id}")).await.text();
    assert!(
        page.contains("<dd><span class=\"date\">1850-03</span>"),
        "{page}"
    );
}

#[tokio::test]
async fn p3_overlapping_partials() {
    let ctx = setup().await;
    ctx.seed("Lamayo", "Ana", "1850-05-10", "1850").await;
    assert_eq!(ctx.count().await, 1);
}

#[tokio::test]
async fn p4_partial_death_before_birth() {
    let ctx = setup().await;
    let res = ctx.create("Lamayo", "Ana", "1851", "1850-12").await;
    assert_invalid(&res, "deathdate");
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn p5_bad_partial() {
    let ctx = setup().await;
    // Part-level equivalents of the old free-text 185, 1850-13, 1850-3, 0000 and abt. 1850.
    // A month of "3" is now valid (it is a select value), so the malformed month is "x".
    for (y, m, d) in [
        ("185", "", ""),
        ("1850", "13", ""),
        ("1850", "x", ""),
        ("0000", "", ""),
        ("abt. 1850", "", ""),
    ] {
        let res = ctx.create_parts(y, m, d).await;
        assert_invalid(&res, "birthdate");
    }
    assert_eq!(ctx.count().await, 0);
}

// ---- Update ---------------------------------------------------------------

#[tokio::test]
async fn u1_edit_valid() {
    let ctx = setup().await;
    let id = ctx.seed("Lamayo", "Ana", "1950-02-01", "").await;
    let before = ctx.rows().await[0].clone();

    let edit = ctx.server.get(&format!("/persons/{id}/edit")).await;
    assert_eq!(edit.status_code(), StatusCode::OK);
    assert!(edit.text().contains("value=\"Lamayo\""));

    let res = ctx
        .post_person(
            &format!("/persons/{id}"),
            &[
                ("surname", "Santos"),
                ("given_name", "Maria"),
                ("birth_year", "1951"),
                ("death_year", "2001"),
                ("death_month", "6"),
            ],
        )
        .await;
    assert_eq!(res.status_code(), StatusCode::SEE_OTHER);
    assert_eq!(res.header("location"), format!("/persons/{id}").as_str());

    let after = ctx.rows().await[0].clone();
    assert_eq!(after.1, "Santos");
    assert_eq!(after.2, "Maria");
    assert_eq!(after.3.as_deref(), Some("1951"));
    assert_eq!(after.4.as_deref(), Some("2001-06"));
    assert_eq!(after.5, before.5, "created_at must not change");
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap();
    assert!(parse(&after.6) >= parse(&before.6));
}

#[tokio::test]
async fn u2_edit_invalid() {
    let ctx = setup().await;
    let id = ctx.seed("Lamayo", "Ana", "1950-01-01", "").await;
    let before = ctx.rows().await;
    let path = format!("/persons/{id}");
    let ahead = date_fields("birth", &two_days_ahead());
    let ahead: Vec<(&str, &str)> = ahead.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let death_ahead = date_fields("death", &two_days_ahead());
    let death_ahead: Vec<(&str, &str)> =
        death_ahead.iter().map(|(k, v)| (*k, v.as_str())).collect();
    fn with<'a>(extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        let mut v = vec![("surname", "L"), ("given_name", "A")];
        v.extend_from_slice(extra);
        v
    }
    let long = "x".repeat(101);
    let cases: Vec<(Vec<(&str, &str)>, &str)> = vec![
        (vec![("surname", " "), ("given_name", "Ana")], "surname"),
        (vec![("surname", "L"), ("given_name", &long)], "given_name"),
        (with(&ahead), "birthdate"),
        (with(&death_ahead), "deathdate"),
        (
            with(&[("birth_year", "1950"), ("death_year", "1949")]),
            "deathdate",
        ),
        (
            with(&[
                ("birth_year", "1950"),
                ("birth_month", "2"),
                ("birth_day", "30"),
            ]),
            "birthdate",
        ),
    ];
    for (fields, field) in cases {
        let res = ctx.post_person(&path, &fields).await;
        assert_invalid(&res, field);
    }
    assert_eq!(ctx.rows().await, before);
}

// ---- Delete ---------------------------------------------------------------

#[tokio::test]
async fn d1_delete_plain_post() {
    let ctx = setup().await;
    let id = ctx.seed("Lamayo", "Ana", "", "").await;
    let res = ctx.server.post(&format!("/persons/{id}/delete")).await;
    assert_eq!(res.status_code(), StatusCode::SEE_OTHER);
    assert_eq!(res.header("location"), "/persons");
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn d2_delete_inline_htmx() {
    let ctx = setup().await;
    let id = ctx.seed("Lamayo", "Ana", "", "").await;
    let res = ctx
        .server
        .post(&format!("/persons/{id}/delete"))
        .add_header("HX-Request", "true")
        .await;
    assert_eq!(res.status_code(), StatusCode::OK);
    assert_eq!(res.text(), "");
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn d3_delete_boosted_form() {
    let ctx = setup().await;
    let id = ctx.seed("Lamayo", "Ana", "", "").await;
    let res = ctx
        .server
        .post(&format!("/persons/{id}/delete"))
        .add_header("HX-Request", "true")
        .add_header("HX-Boosted", "true")
        .await;
    assert_eq!(res.status_code(), StatusCode::SEE_OTHER);
    assert_eq!(res.header("location"), "/persons");
    assert_eq!(ctx.count().await, 0);
}

// ---- Not found ------------------------------------------------------------

async fn assert_not_found_page(res: TestResponse) {
    assert_eq!(res.status_code(), StatusCode::NOT_FOUND);
    let body = res.text();
    assert!(
        body.contains("<title>Not found · Genealogy</title>")
            && text_of(&body).contains("Not found That page or person does not exist."),
        "not the 404 page: {body}"
    );
}

async fn assert_all_id_routes_404(ctx: &Ctx, id: &str) {
    let valid = [("surname", "X"), ("given_name", "Y")];
    assert_not_found_page(ctx.server.get(&format!("/persons/{id}")).await).await;
    assert_not_found_page(ctx.server.get(&format!("/persons/{id}/edit")).await).await;
    assert_not_found_page(ctx.post_person(&format!("/persons/{id}"), &valid).await).await;
    assert_not_found_page(ctx.post_person(&format!("/persons/{id}"), &[]).await).await;
    assert_not_found_page(ctx.server.post(&format!("/persons/{id}/delete")).await).await;
    assert_not_found_page(
        ctx.server
            .post(&format!("/persons/{id}/delete"))
            .add_header("HX-Request", "true")
            .await,
    )
    .await;
}

#[tokio::test]
async fn n1_unknown_id() {
    let ctx = setup().await;
    ctx.seed("Lamayo", "Ana", "", "").await;
    let before = ctx.rows().await;
    assert_all_id_routes_404(&ctx, "999").await;
    assert_eq!(ctx.rows().await, before);
}

#[tokio::test]
async fn n2_non_numeric_id() {
    let ctx = setup().await;
    ctx.seed("Lamayo", "Ana", "", "").await;
    let before = ctx.rows().await;
    assert_all_id_routes_404(&ctx, "abc").await;
    assert_eq!(ctx.rows().await, before);
}

// ---- List -----------------------------------------------------------------

#[tokio::test]
async fn l1_list_order() {
    let ctx = setup().await;
    ctx.seed("smith", "b", "", "").await;
    ctx.seed("Adams", "z", "", "").await;
    ctx.seed("Smith", "a", "", "").await;
    let res = ctx.server.get("/persons").await;
    assert_eq!(res.status_code(), StatusCode::OK);
    // Visible text of each row: avatar initials, surname, given name, gender, two empty dates.
    let body = text_of(&res.text());
    let pos = |needle: &str| {
        body.find(needle)
            .unwrap_or_else(|| panic!("{needle} missing: {body}"))
    };
    let adams = pos("AZ Adams z Unknown — —");
    let smith_a = pos("SA Smith a Unknown — —");
    let smith_b = pos("SB smith b Unknown — —");
    assert!(adams < smith_a && smith_a < smith_b, "{body}");
}

// ---- Misc -----------------------------------------------------------------

#[tokio::test]
async fn root_redirects_to_list() {
    let ctx = setup().await;
    let res = ctx.server.get("/").await;
    assert!(res.status_code().is_redirection());
    assert_eq!(res.header("location"), "/persons");
    assert_eq!(
        ctx.server.get("/persons/new").await.status_code(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn serves_vendored_htmx() {
    let ctx = setup().await;
    let res = ctx.server.get("/static/htmx.min.js").await;
    assert_eq!(res.status_code(), StatusCode::OK);
    assert_eq!(res.header("content-type"), "text/javascript");
    assert!(res.text().contains("version:\"2.0.11\""));
}

// ---- Theme ----------------------------------------------------------------

#[tokio::test]
async fn t1_serves_stylesheet() {
    let ctx = setup().await;
    let res = ctx.server.get("/static/app.css").await;
    assert_eq!(res.status_code(), StatusCode::OK);
    assert_eq!(res.header("content-type"), "text/css");
    assert!(res.text().to_ascii_lowercase().contains("#5e6ad2"));
    let page = ctx.server.get("/persons").await.text();
    assert!(page.contains("<link rel=\"stylesheet\" href=\"/static/app.css\">"));
}

#[tokio::test]
async fn t1b_serves_font() {
    let ctx = setup().await;
    let res = ctx
        .server
        .get("/static/inter-latin-wght-normal.woff2")
        .await;
    assert_eq!(res.status_code(), StatusCode::OK);
    assert_eq!(res.header("content-type"), "font/woff2");
    let bytes = res.as_bytes();
    assert!(bytes.starts_with(b"wOF2"), "not a woff2 file");
    assert!(
        res.header("cache-control")
            .to_str()
            .unwrap()
            .contains("max-age=")
    );
    let css = ctx.server.get("/static/app.css").await.text();
    assert!(css.contains("/static/inter-latin-wght-normal.woff2"));
}

fn chip_date(date: &str, label: &str) -> String {
    format!("<span class=\"date\">{date}</span><span class=\"chip\">{label}</span>")
}

#[tokio::test]
async fn t2_date_chips() {
    let ctx = setup().await;
    let partial = ctx.seed("Lamayo", "Ana", "1850", "1901-06").await;
    let full = ctx.seed("Santos", "Ben", "1950-02-01", "2001-03-04").await;
    let list = ctx.server.get("/persons").await.text();
    let show = ctx.server.get(&format!("/persons/{partial}")).await.text();
    for page in [&list, &show] {
        assert!(page.contains(&chip_date("1850", "year")), "{page}");
        assert!(page.contains(&chip_date("1901-06", "month")), "{page}");
    }
    let show_full = ctx.server.get(&format!("/persons/{full}")).await.text();
    for page in [&list, &show_full] {
        for date in ["1950-02-01", "2001-03-04"] {
            let plain = format!("<span class=\"date\">{date}</span>");
            let at = page
                .find(&plain)
                .unwrap_or_else(|| panic!("{date}: {page}"));
            assert!(
                !page[at + plain.len()..].starts_with("<span class=\"chip\">"),
                "{date} has a chip"
            );
        }
    }
    assert_eq!(show_full.matches("class=\"chip\"").count(), 0);
    assert_eq!(show.matches("class=\"chip\"").count(), 2);
}

#[tokio::test]
async fn t3_missing_dates() {
    let ctx = setup().await;
    let id = ctx.seed("Lamayo", "Ana", "", "").await;
    let dash = "<span class=\"dash\">—</span>";
    let list = ctx.server.get("/persons").await.text();
    assert!(
        list.contains(&format!("<td>{dash}</td>"))
            && list.contains(&format!("<td class=\"max-md:hidden\">{dash}</td>")),
        "{list}"
    );
    let show = ctx.server.get(&format!("/persons/{id}")).await.text();
    assert_eq!(
        show.matches(&format!("<dd>{dash}</dd>")).count(),
        2,
        "{show}"
    );
}

#[tokio::test]
async fn t4_avatar_initials() {
    let ctx = setup().await;
    let id = ctx.seed("Dela Cruz", "maria", "", "").await;
    let avatar = "<span class=\"avatar\" aria-hidden=\"true\">DM</span>";
    assert!(ctx.server.get("/persons").await.text().contains(avatar));
    let show = ctx.server.get(&format!("/persons/{id}")).await.text();
    assert!(show.contains(avatar), "{show}");
}

#[tokio::test]
async fn t5_empty_list() {
    let ctx = setup().await;
    let res = ctx.server.get("/persons").await;
    assert_eq!(res.status_code(), StatusCode::OK);
    let body = res.text();
    let main = section(&body, "<main", "</main>");
    assert!(text_of(main).contains("Start your family tree"), "{main}");
    assert!(main.contains("href=\"/persons/new\""), "{main}");
    assert!(text_of(main).contains("Add person"), "{main}");
    assert!(!body.contains("<table"), "{body}");
}

#[tokio::test]
async fn t6_not_found_uses_shell() {
    let ctx = setup().await;
    let res = ctx.server.get("/persons/999").await;
    assert_eq!(res.status_code(), StatusCode::NOT_FOUND);
    let body = res.text();
    assert!(body.contains("id=\"sidebar\""), "no shell: {body}");
    assert!(body.contains("<link rel=\"stylesheet\" href=\"/static/app.css\">"));
    let main = section(&body, "<main", "</main>");
    assert!(main.contains(">Not found</h1>"), "{main}");
    assert!(
        main.contains("href=\"/persons\">Back to People</a>"),
        "{main}"
    );
}

#[tokio::test]
async fn t7_form_error_alert() {
    let ctx = setup().await;
    let res = ctx
        .post_person(
            "/persons",
            &[
                ("surname", ""),
                ("given_name", "Ana"),
                ("birth_year", "abc"),
            ],
        )
        .await;
    assert_invalid(&res, "surname");
    assert_invalid(&res, "birthdate");
    let body = res.text();
    let alert = section(&body, "role=\"alert\"", "</div>");
    assert!(
        text_of(alert).contains("Please fix the 2 highlighted fields."),
        "{alert}"
    );
    assert_eq!(body.matches("aria-invalid=\"true\"").count(), 2, "{body}");
    let input = section(&body, "<input id=\"surname\"", ">");
    assert!(
        input.contains("aria-invalid=\"true\" aria-describedby=\"surname-error\""),
        "{input}"
    );
    let group = section(
        &body,
        "<div class=\"date-split\" role=\"group\" aria-labelledby=\"birthdate-label\"",
        ">",
    );
    assert!(
        group.contains("aria-invalid=\"true\" aria-describedby=\"birthdate-error\""),
        "{group}"
    );
    // Valid fields keep their entered value and are not marked invalid.
    assert!(body.contains("value=\"Ana\""));
    let given = section(&body, "<input id=\"given_name\"", ">");
    assert!(!given.contains("aria-invalid"), "{given}");

    let one = ctx.create("Lamayo", "", "", "").await;
    assert!(
        text_of(&one.text()).contains("Please fix the 1 highlighted field."),
        "{}",
        one.text()
    );
}

#[tokio::test]
async fn t8_icon_actions_have_names() {
    let ctx = setup().await;
    let id = ctx.seed("Dela Cruz", "Maria", "", "").await;
    let body = ctx.server.get("/persons").await.text();
    let edit = section(&body, &format!("<a href=\"/persons/{id}/edit\""), ">");
    assert!(
        edit.contains("aria-label=\"Edit Maria Dela Cruz\""),
        "{edit}"
    );
    let delete = section(
        &body,
        "<button type=\"submit\" class=\"btn-icon",
        "</button>",
    );
    assert!(
        delete.contains("aria-label=\"Delete Maria Dela Cruz\""),
        "{delete}"
    );
    // The htmx inline delete is unchanged.
    for attr in [
        format!("hx-post=\"/persons/{id}/delete\""),
        "hx-confirm=\"Delete Maria Dela Cruz?\"".to_owned(),
        "hx-target=\"closest tr\"".to_owned(),
        "hx-swap=\"outerHTML\"".to_owned(),
    ] {
        assert!(delete.contains(&attr), "{attr} missing: {delete}");
    }
}

#[tokio::test]
async fn t9_sidebar_links_work_without_js() {
    let ctx = setup().await;
    let body = ctx.server.get("/persons").await.text();
    let nav = section(&body, "<nav aria-label=\"Main\"", "</nav>");
    assert!(nav.contains("<a href=\"/persons\""), "{nav}");
    assert!(nav.contains("<a href=\"/persons/new\""), "{nav}");
    assert!(!nav.contains("<button"), "{nav}");
    assert!(body.contains("<body hx-boost=\"true\">"));
}

// ---- Gender ---------------------------------------------------------------

fn id_from(res: &TestResponse) -> i64 {
    assert_eq!(res.status_code(), StatusCode::SEE_OTHER, "{}", res.text());
    let loc = res.header("location").to_str().unwrap().to_owned();
    loc.trim_start_matches("/persons/").parse().unwrap()
}

/// The `<input>` tag of the gender radio with `code`.
fn gender_radio<'a>(html: &'a str, code: &str) -> &'a str {
    section(
        html,
        &format!("<input type=\"radio\" name=\"gender\" value=\"{code}\""),
        ">",
    )
}

/// The code of the single checked gender radio.
fn checked_gender(html: &str) -> &'static str {
    let checked: Vec<_> = ["M", "F", "U"]
        .into_iter()
        .filter(|c| gender_radio(html, c).contains(" checked"))
        .collect();
    assert_eq!(checked.len(), 1, "expected one checked radio: {html}");
    checked[0]
}

#[tokio::test]
async fn g1_create_with_gender() {
    let ctx = setup().await;
    let id = id_from(&ctx.create_with_gender("Lamayo", "F").await);
    assert_eq!(ctx.genders().await, ["F"]);
    let show = ctx.server.get(&format!("/persons/{id}")).await.text();
    assert!(
        show.contains("<div><dt>Given name</dt><dd>Ana</dd></div>\n    <div><dt>Gender</dt><dd>Female</dd></div>"),
        "{show}"
    );
    let list = ctx.server.get("/persons").await.text();
    assert!(
        list.contains("<td class=\"text-fg-secondary max-md:hidden\">Female</td>"),
        "{list}"
    );
    let head = section(&list, "<thead>", "</thead>");
    assert!(
        text_of(head).contains("Surname Given name Gender Born Died"),
        "{head}"
    );
    assert!(
        section(head, "Given name</th>", "Gender</th>")
            .contains("<th scope=\"col\" class=\"max-md:hidden\">Gender"),
        "{head}"
    );
}

#[tokio::test]
async fn g2_create_without_gender() {
    let ctx = setup().await;
    // Missing field (the four-field helper) and an empty value both mean Unknown.
    let missing = ctx.seed("Lamayo", "Ana", "", "").await;
    id_from(&ctx.create_with_gender("Santos", "").await);
    assert_eq!(ctx.genders().await, ["U", "U"]);
    let show = ctx.server.get(&format!("/persons/{missing}")).await.text();
    assert!(show.contains("<dt>Gender</dt><dd>Unknown</dd>"), "{show}");
    let list = ctx.server.get("/persons").await.text();
    assert_eq!(
        list.matches("<td class=\"text-muted max-md:hidden\">Unknown</td>")
            .count(),
        2,
        "{list}"
    );
}

#[tokio::test]
async fn g3_edit_gender() {
    let ctx = setup().await;
    let id = ctx.seed("Lamayo", "Ana", "1950", "").await;
    assert_eq!(ctx.genders().await, ["U"]);
    let res = ctx
        .post_person(
            &format!("/persons/{id}"),
            &[
                ("surname", "Lamayo"),
                ("given_name", "Ana"),
                ("gender", "M"),
                ("birth_year", "1950"),
            ],
        )
        .await;
    assert_eq!(id_from(&res), id);
    assert_eq!(ctx.genders().await, ["M"]);
    let show = ctx.server.get(&format!("/persons/{id}")).await.text();
    assert!(show.contains("<dt>Gender</dt><dd>Male</dd>"), "{show}");
}

#[tokio::test]
async fn g4_invalid_gender() {
    let ctx = setup().await;
    for bad in ["X", "Z", "male", "Other", "m"] {
        let res = ctx.create_with_gender("Lamayo", bad).await;
        assert_invalid(&res, "gender");
        let body = res.text();
        assert!(
            text_of(&body).contains("Gender must be Male, Female or Unknown."),
            "{body}"
        );
        assert!(
            body.contains("aria-invalid=\"true\" aria-describedby=\"gender-error\""),
            "{body}"
        );
    }
    assert_eq!(ctx.count().await, 0);

    // Editing with a bad value changes nothing.
    let id = id_from(&ctx.create_with_gender("Lamayo", "F").await);
    let before = ctx.rows().await;
    let res = ctx
        .post_person(
            &format!("/persons/{id}"),
            &[
                ("surname", "Santos"),
                ("given_name", "Ana"),
                ("gender", "X"),
            ],
        )
        .await;
    assert_invalid(&res, "gender");
    assert_eq!(ctx.rows().await, before);
    assert_eq!(ctx.genders().await, ["F"]);
}

#[tokio::test]
async fn g5_form_preselect() {
    let ctx = setup().await;
    let new = ctx.server.get("/persons/new").await.text();
    assert_eq!(checked_gender(&new), "U");
    let id = id_from(&ctx.create_with_gender("Lamayo", "F").await);
    let edit = ctx.server.get(&format!("/persons/{id}/edit")).await.text();
    assert_eq!(checked_gender(&edit), "F");
}

#[tokio::test]
async fn g6_errors_keep_choice() {
    let ctx = setup().await;
    let res = ctx.create_with_gender(" ", "M").await;
    assert_invalid(&res, "surname");
    assert_eq!(checked_gender(&res.text()), "M");
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn g7_existing_rows_become_unknown() {
    let pool = memory_pool().await;
    let migrator = sqlx::migrate!();
    // A database from before migration 0002.
    migrator.run_to(1, &pool).await.unwrap();
    sqlx::query(
        "INSERT INTO person (surname, given_name, birthdate, deathdate, created_at, updated_at) \
         VALUES ('Lamayo', 'Ana', '1850', NULL, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .unwrap();

    migrator.run(&pool).await.unwrap();
    // Running again (an app restart) is a no-op.
    migrator.run(&pool).await.unwrap();

    let rows: Vec<(String, String, Option<String>, String)> =
        sqlx::query_as("SELECT surname, given_name, birthdate, gender FROM person")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        rows,
        [(
            "Lamayo".to_owned(),
            "Ana".to_owned(),
            Some("1850".to_owned()),
            "U".to_owned()
        )]
    );
    // The column rejects anything but M, F and U.
    let bad = sqlx::query("UPDATE person SET gender = 'X'")
        .execute(&pool)
        .await;
    assert!(bad.is_err(), "CHECK constraint missing");

    let server = TestServer::new(genealogy::app(pool));
    let list = server.get("/persons").await.text();
    assert!(
        text_of(&list).contains("LA Lamayo Ana Unknown 1850"),
        "{list}"
    );
}

#[tokio::test]
async fn g8_accessible_control() {
    let ctx = setup().await;
    let new = ctx.server.get("/persons/new").await.text();
    let group = section(
        &new,
        "<span class=\"mb-1 block font-medium\" id=\"gender-label\">",
        "</p>",
    );
    assert!(group.contains(">Gender</span>"), "{group}");
    assert!(
        group.contains("role=\"radiogroup\" aria-labelledby=\"gender-label\""),
        "{group}"
    );
    assert_eq!(
        group.matches("type=\"radio\" name=\"gender\"").count(),
        3,
        "{group}"
    );
    assert_eq!(
        text_of(group),
        "Gender Male Female Unknown Leave as Unknown when records don't say."
    );
    // The segmented control sits between the name row and the date row.
    let given = new.find("id=\"given_name\"").unwrap();
    let gender = new.find("id=\"gender-label\"").unwrap();
    let birth = new.find("id=\"birthdate-label\"").unwrap();
    assert!(given < gender && gender < birth);
    assert!(group.contains("class=\"segmented\""), "{group}");
}

// ---- Year / Month / Day date input -----------------------------------------

/// The birthdate as stored, after a successful create from raw parts.
async fn stored_birth(ctx: &Ctx, y: &str, m: &str, d: &str) -> Option<String> {
    let res = ctx.create_parts(y, m, d).await;
    id_from(&res);
    ctx.rows().await.last().unwrap().3.clone()
}

/// The error message shown under `field`.
fn error_text(html: &str, field: &str) -> String {
    let start = format!("id=\"{field}-error\">");
    let p = section(html, &start, "</p>");
    p[start.len()..p.len() - "</p>".len()].trim().to_owned()
}

/// The year `<input>` tag and the selected month and day values of the `key` date group.
fn date_group(html: &str, key: &str) -> (String, Option<String>, Option<String>) {
    let year = section(html, &format!("<input id=\"{key}_year\""), ">").to_owned();
    let selected = |part: &str| {
        let select = section(html, &format!("<select id=\"{key}_{part}\""), "</select>");
        let mut found: Vec<String> = select
            .match_indices(" selected>")
            .map(|(at, _)| {
                let open = select[..at].rfind("<option value=\"").unwrap() + 15;
                select[open..at - 1].to_owned()
            })
            .collect();
        assert!(found.len() <= 1, "{select}");
        found.pop()
    };
    (year, selected("month"), selected("day"))
}

#[tokio::test]
async fn y1_to_y4_precisions() {
    let ctx = setup().await;
    assert_eq!(
        stored_birth(&ctx, "1950", "2", "1").await.as_deref(),
        Some("1950-02-01")
    );
    assert_eq!(
        stored_birth(&ctx, "1921", "4", "").await.as_deref(),
        Some("1921-04")
    );
    assert_eq!(
        stored_birth(&ctx, " 1850 ", "", "").await.as_deref(),
        Some("1850")
    );
    assert_eq!(stored_birth(&ctx, "", "", "").await, None);
    // Fields missing altogether also mean no date.
    let res = ctx
        .post_person("/persons", &[("surname", "Lamayo"), ("given_name", "Ana")])
        .await;
    id_from(&res);
    let rows = ctx.rows().await;
    assert_eq!((rows[4].3.clone(), rows[4].4.clone()), (None, None));
}

#[tokio::test]
async fn y5_y6_structural_errors() {
    let ctx = setup().await;
    let res = ctx.create_parts("1850", "", "12").await;
    assert_invalid(&res, "birthdate");
    assert_eq!(
        error_text(&res.text(), "birthdate"),
        "Choose a month before a day."
    );
    for (m, d) in [("4", ""), ("", "12"), ("4", "12")] {
        let res = ctx.create_parts("", m, d).await;
        assert_invalid(&res, "birthdate");
        assert_eq!(error_text(&res.text(), "birthdate"), "Enter a year.");
    }
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn y7_to_y9_invalid_parts() {
    let ctx = setup().await;
    let invalid = "Birthdate must be YYYY, YYYY-MM or YYYY-MM-DD (a real date, year 0001-9999).";
    for (y, m, d) in [
        ("1950", "2", "30"),
        ("1900", "2", "29"),
        ("185", "", ""),
        ("abc", "", ""),
        ("0000", "", ""),
        ("1850-03", "", ""),
        ("1850", "13", ""),
        ("1850", "0", ""),
        ("1850", "4", "32"),
        ("1850", "x", ""),
        ("1850", "4", "x"),
    ] {
        let res = ctx.create_parts(y, m, d).await;
        assert_invalid(&res, "birthdate");
        assert_eq!(
            error_text(&res.text(), "birthdate"),
            invalid,
            "{y:?} {m:?} {d:?}"
        );
    }
    assert_eq!(ctx.count().await, 0);
    // A leap day is fine.
    assert_eq!(
        stored_birth(&ctx, "2000", "2", "29").await.as_deref(),
        Some("2000-02-29")
    );
}

#[tokio::test]
async fn y10_existing_rules() {
    let ctx = setup().await;
    let next_year = format!("{:04}", today().year() + 1);
    let res = ctx.create_parts(&next_year, "", "").await;
    assert_invalid(&res, "birthdate");
    assert_eq!(
        error_text(&res.text(), "birthdate"),
        "Birthdate cannot be in the future."
    );
    let res = ctx
        .post_person(
            "/persons",
            &[
                ("surname", "Lamayo"),
                ("given_name", "Ana"),
                ("birth_year", "1851"),
                ("death_year", "1850"),
                ("death_month", "12"),
            ],
        )
        .await;
    assert_invalid(&res, "deathdate");
    assert_eq!(
        error_text(&res.text(), "deathdate"),
        "Deathdate must be on or after the birthdate."
    );
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn y10b_old_single_fields_ignored() {
    let ctx = setup().await;
    let res = ctx
        .post_person(
            "/persons",
            &[
                ("surname", "Lamayo"),
                ("given_name", "Ana"),
                ("birthdate", "1850"),
                ("deathdate", "1901"),
            ],
        )
        .await;
    id_from(&res);
    let row = &ctx.rows().await[0];
    assert_eq!((row.3.clone(), row.4.clone()), (None, None));
}

#[tokio::test]
async fn y11_edit_preselects_parts() {
    let ctx = setup().await;
    let id = ctx.seed("Lamayo", "Ana", "1921-04", "1990-06-03").await;
    let edit = ctx.server.get(&format!("/persons/{id}/edit")).await.text();
    let (year, month, day) = date_group(&edit, "birth");
    assert!(year.contains("value=\"1921\""), "{year}");
    assert_eq!((month.as_deref(), day), (Some("4"), None));
    let (year, month, day) = date_group(&edit, "death");
    assert!(year.contains("value=\"1990\""), "{year}");
    assert_eq!((month.as_deref(), day.as_deref()), (Some("6"), Some("3")));
    // The "— day" option is the default, so nothing else is selected for a month-only date.
    assert!(edit.contains("<option value=\"\">— day</option>"));
    // The preview shows the stored value and its chip.
    let hint = section(&edit, "id=\"birthdate-hint\"", "</p>");
    assert!(text_of(hint).contains("Saved as 1921-04 month"), "{hint}");
    // Saving the untouched form keeps the stored values.
    let res = ctx
        .post_person(
            &format!("/persons/{id}"),
            &[
                ("surname", "Lamayo"),
                ("given_name", "Ana"),
                ("birth_year", "1921"),
                ("birth_month", "4"),
                ("birth_day", ""),
                ("death_year", "1990"),
                ("death_month", "6"),
                ("death_day", "3"),
            ],
        )
        .await;
    assert_eq!(id_from(&res), id);
    let row = &ctx.rows().await[0];
    assert_eq!(
        (row.3.as_deref(), row.4.as_deref()),
        (Some("1921-04"), Some("1990-06-03"))
    );
}

#[tokio::test]
async fn y12_errors_keep_parts() {
    let ctx = setup().await;
    let res = ctx
        .post_person(
            "/persons",
            &[
                ("surname", " "),
                ("given_name", "Ana"),
                ("death_year", "1990"),
                ("death_month", "6"),
                ("death_day", ""),
            ],
        )
        .await;
    assert_invalid(&res, "surname");
    let body = res.text();
    let (year, month, day) = date_group(&body, "death");
    assert!(year.contains("value=\"1990\""), "{year}");
    assert_eq!((month.as_deref(), day), (Some("6"), None));
    // A date error keeps the entered parts too.
    let res = ctx.create_parts("1850", "", "12").await;
    let (year, month, day) = date_group(&res.text(), "birth");
    assert!(year.contains("value=\"1850\""), "{year}");
    assert_eq!((month, day.as_deref()), (None, Some("12")));
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn y13_accessible_groups() {
    let ctx = setup().await;
    let new = ctx.server.get("/persons/new").await.text();
    for (key, name, label) in [
        ("birth", "birthdate", "Birthdate"),
        ("death", "deathdate", "Deathdate"),
    ] {
        assert!(
            new.contains(&format!(
                "<span class=\"mb-1 block font-medium\" id=\"{name}-label\">{label}</span>"
            )),
            "{new}"
        );
        let group = section(&new, &format!("aria-labelledby=\"{name}-label\""), "</div>");
        assert!(
            new.contains(&format!(
                "<div class=\"date-split\" role=\"group\" aria-labelledby=\"{name}-label\""
            )),
            "{new}"
        );
        assert!(
            group.contains(&format!("aria-describedby=\"{name}-hint\"")),
            "{group}"
        );
        assert!(!group.contains("aria-invalid"), "{group}");
        for (part, input) in [("year", "input"), ("month", "select"), ("day", "select")] {
            let tag = section(&new, &format!("<{input} id=\"{key}_{part}\""), ">");
            assert!(tag.contains(&format!("name=\"{key}_{part}\"")), "{tag}");
            assert!(
                tag.contains(&format!("aria-label=\"{label} {part}\"")),
                "{tag}"
            );
        }
        let (year, month, day) = date_group(&new, key);
        assert!(
            year.contains("value=\"\"") && year.contains("maxlength=\"4\""),
            "{year}"
        );
        assert_eq!((month, day), (None, None));
        let month = section(&new, &format!("<select id=\"{key}_month\""), "</select>");
        assert_eq!(
            text_of(month),
            "— month January February March April May June July August September October November December"
        );
        assert_eq!(month.matches("<option").count(), 13);
        assert!(month.contains("<option value=\"12\">December</option>"));
        let day = section(&new, &format!("<select id=\"{key}_day\""), "</select>");
        assert_eq!(day.matches("<option").count(), 32);
        assert!(
            day.contains("<option value=\"\">— day</option>")
                && day.contains("<option value=\"31\">31</option>")
        );
        let hint = section(&new, &format!("id=\"{name}-hint\""), "</p>");
        assert!(
            text_of(hint).contains("Leave empty if unknown. Month and day are optional."),
            "{hint}"
        );
    }
    // Without JavaScript nothing is disabled.
    let form = section(&new, "<form", "</form>");
    assert!(!form.contains("disabled"), "{form}");
    // The enhancement script ships in the shell, so it survives boosted navigation.
    assert!(new.contains("querySelectorAll(\"[data-date]\")"));
    assert!(new.contains("htmx:afterSettle\", init"));

    // In error, the group is marked invalid and points at the message.
    let res = ctx.create_parts("1850", "", "12").await;
    let body = res.text();
    let group = section(
        &body,
        "role=\"group\" aria-labelledby=\"birthdate-label\"",
        ">",
    );
    assert!(
        group.contains("aria-invalid=\"true\" aria-describedby=\"birthdate-error\""),
        "{group}"
    );
    // The hint is replaced by the error, not shown next to it.
    assert!(!body.contains("id=\"birthdate-hint\""), "{body}");
    assert!(body.contains("id=\"deathdate-hint\""), "{body}");
}
