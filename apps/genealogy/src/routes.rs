//! HTTP routes and page templates.

use askama::Template;
use askama_web::WebTemplate;
use axum::Router;
use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use chrono::Utc;
use sqlx::SqlitePool;
use tower_http::trace::TraceLayer;

use crate::error::AppError;
use crate::person::{self, FieldErrors, Person, PersonForm};

const HTMX_JS: &str = include_str!("../static/htmx.min.js");

pub fn router(pool: SqlitePool) -> Router {
    Router::new()
        .route("/", get(|| async { Redirect::to("/persons") }))
        .route("/persons", get(list).post(create))
        .route("/persons/new", get(new_form))
        .route("/persons/{id}", get(show).post(update))
        .route("/persons/{id}/edit", get(edit_form))
        .route("/persons/{id}/delete", post(delete))
        .route("/static/htmx.min.js", get(htmx_js))
        .fallback(|| async { AppError::NotFound })
        .layer(TraceLayer::new_for_http())
        .with_state(pool)
}

type AppResult<T> = Result<T, AppError>;

fn parse_id(raw: &str) -> AppResult<i64> {
    raw.parse().map_err(|_| AppError::NotFound)
}

#[derive(Template, WebTemplate)]
#[template(path = "list.html")]
struct ListTemplate {
    persons: Vec<Person>,
}

#[derive(Template, WebTemplate)]
#[template(path = "show.html")]
struct ShowTemplate {
    person: Person,
}

#[derive(Template, WebTemplate)]
#[template(path = "form.html")]
struct FormTemplate {
    title: String,
    action: String,
    cancel: String,
    form: PersonForm,
    errors: FieldErrors,
}

impl FormTemplate {
    fn new_person(form: PersonForm, errors: FieldErrors) -> Self {
        Self {
            title: "New person".into(),
            action: "/persons".into(),
            cancel: "/persons".into(),
            form,
            errors,
        }
    }

    fn edit_person(id: i64, form: PersonForm, errors: FieldErrors) -> Self {
        Self {
            title: "Edit person".into(),
            action: format!("/persons/{id}"),
            cancel: format!("/persons/{id}"),
            form,
            errors,
        }
    }
}

async fn htmx_js() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/javascript")], HTMX_JS)
}

async fn list(State(pool): State<SqlitePool>) -> AppResult<ListTemplate> {
    Ok(ListTemplate {
        persons: person::list(&pool).await?,
    })
}

async fn new_form() -> FormTemplate {
    FormTemplate::new_person(PersonForm::default(), FieldErrors::default())
}

async fn create(
    State(pool): State<SqlitePool>,
    Form(form): Form<PersonForm>,
) -> AppResult<Response> {
    match person::validate(&form, Utc::now().date_naive()) {
        Ok(new) => {
            let id = person::insert(&pool, &new).await?;
            Ok(Redirect::to(&format!("/persons/{id}")).into_response())
        }
        Err(errors) => Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            FormTemplate::new_person(form, errors),
        )
            .into_response()),
    }
}

async fn show(State(pool): State<SqlitePool>, Path(id): Path<String>) -> AppResult<ShowTemplate> {
    let id = parse_id(&id)?;
    let person = person::get(&pool, id).await?.ok_or(AppError::NotFound)?;
    Ok(ShowTemplate { person })
}

async fn edit_form(
    State(pool): State<SqlitePool>,
    Path(id): Path<String>,
) -> AppResult<FormTemplate> {
    let id = parse_id(&id)?;
    let person = person::get(&pool, id).await?.ok_or(AppError::NotFound)?;
    Ok(FormTemplate::edit_person(
        id,
        PersonForm::from(&person),
        FieldErrors::default(),
    ))
}

async fn update(
    State(pool): State<SqlitePool>,
    Path(id): Path<String>,
    Form(form): Form<PersonForm>,
) -> AppResult<Response> {
    let id = parse_id(&id)?;
    if person::get(&pool, id).await?.is_none() {
        return Err(AppError::NotFound);
    }
    match person::validate(&form, Utc::now().date_naive()) {
        Ok(new) => {
            if !person::update(&pool, id, &new).await? {
                return Err(AppError::NotFound);
            }
            Ok(Redirect::to(&format!("/persons/{id}")).into_response())
        }
        Err(errors) => Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            FormTemplate::edit_person(id, form, errors),
        )
            .into_response()),
    }
}

async fn delete(
    State(pool): State<SqlitePool>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let id = parse_id(&id)?;
    if !person::delete(&pool, id).await? {
        return Err(AppError::NotFound);
    }
    // Inline htmx delete from the list: empty 200 so the row is swapped out.
    // Boosted forms also send HX-Request, so they must get the redirect instead.
    let inline = headers.contains_key("hx-request") && !headers.contains_key("hx-boosted");
    if inline {
        Ok(StatusCode::OK.into_response())
    } else {
        Ok(Redirect::to("/persons").into_response())
    }
}
