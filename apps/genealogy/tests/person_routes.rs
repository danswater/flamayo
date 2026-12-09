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

async fn setup() -> Ctx {
    // `sqlite::memory:` is per connection: pin exactly one that is never recycled.
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .min_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connect_with(SqliteConnectOptions::from_str("sqlite::memory:").unwrap())
        .await
        .unwrap();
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

    async fn create(&self, surname: &str, given: &str, birth: &str, death: &str) -> TestResponse {
        self.post_person(
            "/persons",
            &[
                ("surname", surname),
                ("given_name", given),
                ("birthdate", birth),
                ("deathdate", death),
            ],
        )
        .await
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
    assert!(res.text().contains("value=\"1950-02-01\""));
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
    for bad in ["1950-13-40", "1950-02-30", "abc"] {
        let res = ctx.create("Lamayo", "Ana", bad, "").await;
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
            &[("surname", "Lamayo"), ("birthdate", ""), ("deathdate", "")],
        )
        .await;
    assert_invalid(&res, "given_name");
    assert_eq!(ctx.count().await, 0);
}

#[tokio::test]
async fn all_field_errors_shown_at_once() {
    let ctx = setup().await;
    let res = ctx.create("", "", "abc", &two_days_ahead()).await;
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
    let page = ctx.server.get(&format!("/persons/{id}")).await.text();
    assert!(
        page.contains("<dd>1850</dd>") && page.contains("<dd>1901</dd>"),
        "{page}"
    );
    let list = ctx.server.get("/persons").await.text();
    assert!(
        list.contains("<td>1850</td>") && list.contains("<td>1901</td>"),
        "{list}"
    );
}

#[tokio::test]
async fn p2_year_month() {
    let ctx = setup().await;
    let id = ctx.seed("Lamayo", "Ana", "1850-03", "").await;
    assert_eq!(ctx.rows().await[0].3.as_deref(), Some("1850-03"));
    let page = ctx.server.get(&format!("/persons/{id}")).await.text();
    assert!(page.contains("<dd>1850-03</dd>"), "{page}");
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
    for bad in ["185", "1850-13", "1850-3", "0000", "abt. 1850"] {
        let res = ctx.create("Lamayo", "Ana", bad, "").await;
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
                ("birthdate", "1951"),
                ("deathdate", "2001-06"),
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
    let cases: [(&[(&str, &str)], &str); 6] = [
        (&[("surname", " "), ("given_name", "Ana")], "surname"),
        (
            &[("surname", "L"), ("given_name", &*"x".repeat(101))],
            "given_name",
        ),
        (
            &[
                ("surname", "L"),
                ("given_name", "A"),
                ("birthdate", &*two_days_ahead()),
            ],
            "birthdate",
        ),
        (
            &[
                ("surname", "L"),
                ("given_name", "A"),
                ("deathdate", &*two_days_ahead()),
            ],
            "deathdate",
        ),
        (
            &[
                ("surname", "L"),
                ("given_name", "A"),
                ("birthdate", "1950"),
                ("deathdate", "1949"),
            ],
            "deathdate",
        ),
        (
            &[
                ("surname", "L"),
                ("given_name", "A"),
                ("birthdate", "1950-02-30"),
            ],
            "birthdate",
        ),
    ];
    for (fields, field) in cases {
        let res = ctx.post_person(&path, fields).await;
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
        body.contains("<h1>Not found</h1>"),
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
    // Collapse whitespace so the check does not depend on template indentation.
    let body = res.text().split_whitespace().collect::<Vec<_>>().join(" ");
    let pos = |needle: &str| {
        body.find(needle)
            .unwrap_or_else(|| panic!("{needle} missing"))
    };
    let adams = pos(">Adams</a>");
    let smith_a = pos(">Smith</a></td> <td>a</td>");
    let smith_b = pos(">smith</a></td> <td>b</td>");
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
