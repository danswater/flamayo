//! Person model, partial dates, validation and repository functions.

use std::fmt;

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::Deserialize;
use sqlx::error::BoxDynError;
use sqlx::sqlite::{SqliteTypeInfo, SqliteValueRef};
use sqlx::{Decode, FromRow, Sqlite, SqlitePool, Type};

/// Maximum length of a name, in characters, after trimming.
pub const MAX_NAME_CHARS: usize = 100;

/// A date known to year, year-month or full-day precision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartialDate {
    Year(i32),
    YearMonth(i32, u32),
    Full(NaiveDate),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("must be YYYY, YYYY-MM or YYYY-MM-DD (a real date, year 0001-9999)")]
pub struct PartialDateError;

impl PartialDate {
    /// Parse `YYYY`, `YYYY-MM` or `YYYY-MM-DD` (input is trimmed first).
    pub fn parse(input: &str) -> Result<Self, PartialDateError> {
        let s = input.trim();
        let b = s.as_bytes();
        let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
        let shape_ok = match b.len() {
            4 => digits(0..4),
            7 => digits(0..4) && b[4] == b'-' && digits(5..7),
            10 => digits(0..4) && b[4] == b'-' && digits(5..7) && b[7] == b'-' && digits(8..10),
            _ => false,
        };
        if !shape_ok {
            return Err(PartialDateError);
        }
        // Shape is all ASCII digits in these slices, so parsing cannot fail.
        let year: i32 = s[0..4].parse().map_err(|_| PartialDateError)?;
        if !(1..=9999).contains(&year) {
            return Err(PartialDateError);
        }
        match b.len() {
            4 => Ok(Self::Year(year)),
            7 => {
                let month: u32 = s[5..7].parse().map_err(|_| PartialDateError)?;
                if !(1..=12).contains(&month) {
                    return Err(PartialDateError);
                }
                Ok(Self::YearMonth(year, month))
            }
            _ => NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .map(Self::Full)
                .map_err(|_| PartialDateError),
        }
    }

    /// First day covered by this date.
    pub fn earliest(&self) -> NaiveDate {
        match *self {
            Self::Year(y) => ymd(y, 1, 1),
            Self::YearMonth(y, m) => ymd(y, m, 1),
            Self::Full(d) => d,
        }
    }

    /// Precision shown as a chip after a partial date: "year", "month", or none for a full date.
    pub fn precision_label(&self) -> Option<&'static str> {
        match self {
            Self::Year(_) => Some("year"),
            Self::YearMonth(..) => Some("month"),
            Self::Full(_) => None,
        }
    }

    /// Last day covered by this date.
    pub fn latest(&self) -> NaiveDate {
        match *self {
            Self::Year(y) => ymd(y, 12, 31),
            Self::YearMonth(y, m) => {
                let first_of_next = if m == 12 {
                    ymd(y + 1, 1, 1)
                } else {
                    ymd(y, m + 1, 1)
                };
                first_of_next.pred_opt().expect("date in range")
            }
            Self::Full(d) => d,
        }
    }
}

fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).expect("valid calendar date")
}

impl fmt::Display for PartialDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Year(y) => write!(f, "{y:04}"),
            Self::YearMonth(y, m) => write!(f, "{y:04}-{m:02}"),
            Self::Full(d) => write!(f, "{:04}-{:02}-{:02}", d.year(), d.month(), d.day()),
        }
    }
}

// Stored as TEXT: decode through `String`, encode by binding `to_string()` in the repo.
impl Type<Sqlite> for PartialDate {
    fn type_info() -> SqliteTypeInfo {
        <String as Type<Sqlite>>::type_info()
    }

    fn compatible(ty: &SqliteTypeInfo) -> bool {
        <String as Type<Sqlite>>::compatible(ty)
    }
}

impl<'r> Decode<'r, Sqlite> for PartialDate {
    fn decode(value: SqliteValueRef<'r>) -> Result<Self, BoxDynError> {
        let s = <String as Decode<Sqlite>>::decode(value)?;
        Ok(PartialDate::parse(&s)?)
    }
}

/// A person's gender, stored as a GEDCOM SEX code (`M`, `F` or `U`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Gender {
    Male,
    Female,
    #[default]
    Unknown,
}

impl Gender {
    /// Every value, in the order the form shows them.
    pub const ALL: [Gender; 3] = [Gender::Male, Gender::Female, Gender::Unknown];

    /// Parse a stored or submitted code: exactly `M`, `F` or `U`.
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "M" => Some(Self::Male),
            "F" => Some(Self::Female),
            "U" => Some(Self::Unknown),
            _ => None,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Male => "M",
            Self::Female => "F",
            Self::Unknown => "U",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Male => "Male",
            Self::Female => "Female",
            Self::Unknown => "Unknown",
        }
    }

    pub fn is_unknown(&self) -> bool {
        *self == Self::Unknown
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown gender code {0:?}")]
pub struct GenderCodeError(String);

// Stored as TEXT: decode through `String`, encode by binding `code()` in the repo.
impl Type<Sqlite> for Gender {
    fn type_info() -> SqliteTypeInfo {
        <String as Type<Sqlite>>::type_info()
    }

    fn compatible(ty: &SqliteTypeInfo) -> bool {
        <String as Type<Sqlite>>::compatible(ty)
    }
}

impl<'r> Decode<'r, Sqlite> for Gender {
    fn decode(value: SqliteValueRef<'r>) -> Result<Self, BoxDynError> {
        let s = <String as Decode<Sqlite>>::decode(value)?;
        Ok(Gender::from_code(&s).ok_or(GenderCodeError(s))?)
    }
}

/// A stored person.
#[derive(Debug, Clone, FromRow)]
pub struct Person {
    pub id: i64,
    pub surname: String,
    pub given_name: String,
    pub gender: Gender,
    pub birthdate: Option<PartialDate>,
    pub deathdate: Option<PartialDate>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Person {
    /// Avatar initials: first letter of the surname, then of the given name, uppercased.
    pub fn initials(&self) -> String {
        [&self.surname, &self.given_name]
            .iter()
            .filter_map(|name| name.trim().chars().next())
            .filter_map(|c| c.to_uppercase().next())
            .collect()
    }
}

/// Raw form input; every field defaults to empty so a missing field is validated, not rejected.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PersonForm {
    #[serde(default)]
    pub surname: String,
    #[serde(default)]
    pub given_name: String,
    /// A gender code; empty (or missing) means Unknown.
    #[serde(default)]
    pub gender: String,
    /// Birthdate parts: a 4-digit year, a month `1`-`12` and a day `1`-`31`; each may be empty.
    #[serde(default)]
    pub birth_year: String,
    #[serde(default)]
    pub birth_month: String,
    #[serde(default)]
    pub birth_day: String,
    /// Deathdate parts, as for the birthdate.
    #[serde(default)]
    pub death_year: String,
    #[serde(default)]
    pub death_month: String,
    #[serde(default)]
    pub death_day: String,
}

/// Split a stored date into form parts: `("1921", "4", "")` for `1921-04`.
fn date_parts(date: Option<PartialDate>) -> (String, String, String) {
    match date {
        None => Default::default(),
        Some(PartialDate::Year(y)) => (format!("{y:04}"), String::new(), String::new()),
        Some(PartialDate::YearMonth(y, m)) => (format!("{y:04}"), m.to_string(), String::new()),
        Some(PartialDate::Full(d)) => (
            format!("{:04}", d.year()),
            d.month().to_string(),
            d.day().to_string(),
        ),
    }
}

impl From<&Person> for PersonForm {
    fn from(p: &Person) -> Self {
        let (birth_year, birth_month, birth_day) = date_parts(p.birthdate);
        let (death_year, death_month, death_day) = date_parts(p.deathdate);
        Self {
            surname: p.surname.clone(),
            given_name: p.given_name.clone(),
            gender: p.gender.code().to_owned(),
            birth_year,
            birth_month,
            birth_day,
            death_year,
            death_month,
            death_day,
        }
    }
}

/// Month names, January first; the form posts their 1-based position.
pub const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// One Year / Month / Day group of the form, ready to render.
#[derive(Debug, Clone)]
pub struct DateInput<'a> {
    /// Form field prefix: `birth` or `death`.
    pub key: &'static str,
    /// Error slot and element id prefix: `birthdate` or `deathdate`.
    pub name: &'static str,
    /// Visible label: `Birthdate` or `Deathdate`.
    pub label: &'static str,
    pub year: &'a str,
    pub month: &'a str,
    pub day: &'a str,
    pub error: Option<&'a str>,
}

/// A submitted month or day part as a number, if it is plain ASCII digits.
fn part_number(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

impl DateInput<'_> {
    pub fn month_is(&self, n: &usize) -> bool {
        part_number(self.month).is_some_and(|m| m as usize == *n)
    }

    pub fn day_is(&self, n: &u32) -> bool {
        part_number(self.day) == Some(*n)
    }

    /// The date the entered parts would be saved as, if they form a valid one.
    pub fn preview(&self) -> Option<PartialDate> {
        compose_date(self.label, self.year, self.month, self.day)
            .ok()
            .filter(|s| !s.is_empty())
            .and_then(|s| PartialDate::parse(&s).ok())
    }
}

impl PersonForm {
    /// Whether the radio for `gender` should be checked: the submitted code, with empty meaning Unknown.
    pub fn gender_checked(&self, gender: &Gender) -> bool {
        match self.gender.as_str() {
            "" => gender.is_unknown(),
            code => code == gender.code(),
        }
    }

    /// The Birthdate and Deathdate groups, with their entered parts and errors.
    pub fn date_inputs<'a>(&'a self, errors: &'a FieldErrors) -> [DateInput<'a>; 2] {
        [
            DateInput {
                key: "birth",
                name: "birthdate",
                label: "Birthdate",
                year: &self.birth_year,
                month: &self.birth_month,
                day: &self.birth_day,
                error: errors.birthdate.as_deref(),
            },
            DateInput {
                key: "death",
                name: "deathdate",
                label: "Deathdate",
                year: &self.death_year,
                month: &self.death_month,
                day: &self.death_day,
                error: errors.deathdate.as_deref(),
            },
        ]
    }
}

/// Validated person data, ready to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPerson {
    pub surname: String,
    pub given_name: String,
    pub gender: Gender,
    pub birthdate: Option<PartialDate>,
    pub deathdate: Option<PartialDate>,
}

/// One message per failing field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FieldErrors {
    pub surname: Option<String>,
    pub given_name: Option<String>,
    pub gender: Option<String>,
    pub birthdate: Option<String>,
    pub deathdate: Option<String>,
}

impl FieldErrors {
    pub fn is_empty(&self) -> bool {
        self.surname.is_none()
            && self.given_name.is_none()
            && self.gender.is_none()
            && self.birthdate.is_none()
            && self.deathdate.is_none()
    }

    /// Number of fields with an error.
    pub fn count(&self) -> usize {
        [
            &self.surname,
            &self.given_name,
            &self.gender,
            &self.birthdate,
            &self.deathdate,
        ]
        .iter()
        .filter(|e| e.is_some())
        .count()
    }
}

fn validate_name(raw: &str, label: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        Err(format!("{label} is required."))
    } else if name.chars().count() > MAX_NAME_CHARS {
        Err(format!(
            "{label} must be at most {MAX_NAME_CHARS} characters."
        ))
    } else {
        Ok(name.to_owned())
    }
}

fn validate_gender(raw: &str) -> Result<Gender, String> {
    match raw {
        "" => Ok(Gender::Unknown),
        code => Gender::from_code(code)
            .ok_or_else(|| "Gender must be Male, Female or Unknown.".to_owned()),
    }
}

/// Combine Year / Month / Day parts into `YYYY`, `YYYY-MM` or `YYYY-MM-DD` (empty for no date).
///
/// Only the shape is checked here: a 4-digit year, a month 1-12, a day 1-31, and no day without a
/// month. Real-date, year-range and future checks stay with [`PartialDate::parse`] and `validate`.
pub fn compose_date(label: &str, year: &str, month: &str, day: &str) -> Result<String, String> {
    let (year, month, day) = (year.trim(), month.trim(), day.trim());
    if year.is_empty() {
        return if month.is_empty() && day.is_empty() {
            Ok(String::new())
        } else {
            Err("Enter a year.".to_owned())
        };
    }
    if month.is_empty() && !day.is_empty() {
        return Err("Choose a month before a day.".to_owned());
    }
    let invalid = || format!("{label} {PartialDateError}.");
    if year.len() != 4 || !year.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    let mut out = year.to_owned();
    if !month.is_empty() {
        let m = part_number(month)
            .filter(|m| (1..=12).contains(m))
            .ok_or_else(invalid)?;
        out.push_str(&format!("-{m:02}"));
        if !day.is_empty() {
            let d = part_number(day)
                .filter(|d| (1..=31).contains(d))
                .ok_or_else(invalid)?;
            out.push_str(&format!("-{d:02}"));
        }
    }
    Ok(out)
}

fn validate_date(raw: &str, label: &str, today: NaiveDate) -> Result<Option<PartialDate>, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let date = PartialDate::parse(s).map_err(|e| format!("{label} {e}."))?;
    if date.earliest() > today {
        return Err(format!("{label} cannot be in the future."));
    }
    Ok(Some(date))
}

/// Validate a submitted form, collecting every field's error at once.
pub fn validate(form: &PersonForm, today: NaiveDate) -> Result<NewPerson, FieldErrors> {
    let mut errors = FieldErrors::default();
    let surname = validate_name(&form.surname, "Surname").map_err(|e| errors.surname = Some(e));
    let given_name =
        validate_name(&form.given_name, "Given name").map_err(|e| errors.given_name = Some(e));
    let gender = validate_gender(&form.gender).map_err(|e| errors.gender = Some(e));
    let date = |label: &str, y: &str, m: &str, d: &str| {
        compose_date(label, y, m, d).and_then(|s| validate_date(&s, label, today))
    };
    let birthdate = date(
        "Birthdate",
        &form.birth_year,
        &form.birth_month,
        &form.birth_day,
    )
    .map_err(|e| errors.birthdate = Some(e));
    let deathdate = date(
        "Deathdate",
        &form.death_year,
        &form.death_month,
        &form.death_day,
    )
    .map_err(|e| errors.deathdate = Some(e));

    if let (Ok(Some(birth)), Ok(Some(death))) = (&birthdate, &deathdate)
        && death.latest() < birth.earliest()
    {
        errors.deathdate = Some("Deathdate must be on or after the birthdate.".to_owned());
    }

    match (surname, given_name, gender, birthdate, deathdate) {
        (Ok(surname), Ok(given_name), Ok(gender), Ok(birthdate), Ok(deathdate))
            if errors.is_empty() =>
        {
            Ok(NewPerson {
                surname,
                given_name,
                gender,
                birthdate,
                deathdate,
            })
        }
        _ => Err(errors),
    }
}

// ---- Repository -----------------------------------------------------------

pub async fn list(pool: &SqlitePool) -> sqlx::Result<Vec<Person>> {
    sqlx::query_as::<_, Person>(
        "SELECT id, surname, given_name, gender, birthdate, deathdate, created_at, updated_at \
         FROM person ORDER BY lower(surname), lower(given_name), id",
    )
    .fetch_all(pool)
    .await
}

pub async fn get(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<Person>> {
    sqlx::query_as::<_, Person>(
        "SELECT id, surname, given_name, gender, birthdate, deathdate, created_at, updated_at \
         FROM person WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

pub async fn insert(pool: &SqlitePool, p: &NewPerson) -> sqlx::Result<i64> {
    let now = Utc::now();
    let result = sqlx::query(
        "INSERT INTO person (surname, given_name, gender, birthdate, deathdate, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&p.surname)
    .bind(&p.given_name)
    .bind(p.gender.code())
    .bind(p.birthdate.map(|d| d.to_string()))
    .bind(p.deathdate.map(|d| d.to_string()))
    .bind(now)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(result.last_insert_rowid())
}

/// Returns `false` if no person has this id.
pub async fn update(pool: &SqlitePool, id: i64, p: &NewPerson) -> sqlx::Result<bool> {
    let result = sqlx::query(
        "UPDATE person SET surname = ?, given_name = ?, gender = ?, birthdate = ?, \
         deathdate = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&p.surname)
    .bind(&p.given_name)
    .bind(p.gender.code())
    .bind(p.birthdate.map(|d| d.to_string()))
    .bind(p.deathdate.map(|d| d.to_string()))
    .bind(Utc::now())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// Returns `false` if no person has this id.
pub async fn delete(pool: &SqlitePool, id: i64) -> sqlx::Result<bool> {
    let result = sqlx::query("DELETE FROM person WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn parses_three_precisions() {
        assert_eq!(PartialDate::parse("1850"), Ok(PartialDate::Year(1850)));
        assert_eq!(
            PartialDate::parse(" 1850-03 "),
            Ok(PartialDate::YearMonth(1850, 3))
        );
        assert_eq!(
            PartialDate::parse("1850-03-12"),
            Ok(PartialDate::Full(d(1850, 3, 12)))
        );
        assert_eq!(PartialDate::parse("0001"), Ok(PartialDate::Year(1)));
    }

    #[test]
    fn rejects_bad_input() {
        for bad in [
            "",
            "185",
            "18500",
            "1850-13",
            "1850-00",
            "1850-3",
            "0000",
            "0000-01",
            "0000-01-01",
            "abt. 1850",
            "1850-02-30",
            "1950-13-40",
            "abc",
            "+850",
            "1850-1-01",
            "1850/03",
            "1850-03-1",
            "１８５０",
        ] {
            assert_eq!(PartialDate::parse(bad), Err(PartialDateError), "{bad:?}");
        }
    }

    #[test]
    fn earliest_and_latest() {
        let y = PartialDate::Year(1850);
        assert_eq!((y.earliest(), y.latest()), (d(1850, 1, 1), d(1850, 12, 31)));
        let feb_leap = PartialDate::YearMonth(2000, 2);
        assert_eq!(
            (feb_leap.earliest(), feb_leap.latest()),
            (d(2000, 2, 1), d(2000, 2, 29))
        );
        let feb = PartialDate::YearMonth(1900, 2);
        assert_eq!(feb.latest(), d(1900, 2, 28));
        assert_eq!(PartialDate::YearMonth(1850, 1).latest(), d(1850, 1, 31));
        assert_eq!(PartialDate::YearMonth(1850, 4).latest(), d(1850, 4, 30));
        assert_eq!(PartialDate::YearMonth(1850, 12).latest(), d(1850, 12, 31));
        assert_eq!(PartialDate::YearMonth(9999, 12).latest(), d(9999, 12, 31));
        let full = PartialDate::Full(d(1850, 3, 12));
        assert_eq!(
            (full.earliest(), full.latest()),
            (d(1850, 3, 12), d(1850, 3, 12))
        );
    }

    #[test]
    fn displays_as_entered() {
        for s in ["1850", "1850-03", "1850-03-12", "0042", "0042-01-05"] {
            assert_eq!(PartialDate::parse(s).unwrap().to_string(), s);
        }
    }

    #[test]
    fn precision_labels() {
        assert_eq!(PartialDate::Year(1850).precision_label(), Some("year"));
        assert_eq!(
            PartialDate::YearMonth(1850, 3).precision_label(),
            Some("month")
        );
        assert_eq!(PartialDate::Full(d(1850, 3, 12)).precision_label(), None);
    }

    fn person(surname: &str, given_name: &str) -> Person {
        Person {
            id: 1,
            surname: surname.into(),
            given_name: given_name.into(),
            gender: Gender::Unknown,
            birthdate: None,
            deathdate: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn initials_are_unicode_safe() {
        assert_eq!(person("Dela Cruz", "maria").initials(), "DM");
        assert_eq!(person("émile", "Ångström").initials(), "ÉÅ");
        assert_eq!(person("łukasz", "żaneta").initials(), "ŁŻ");
        assert_eq!(person("ß", "a").initials(), "SA");
        assert_eq!(person("李", "小龙").initials(), "李小");
        assert_eq!(person("", "ana").initials(), "A");
    }

    #[test]
    fn counts_field_errors() {
        assert_eq!(FieldErrors::default().count(), 0);
        let errs = FieldErrors {
            surname: Some("x".into()),
            deathdate: Some("y".into()),
            ..Default::default()
        };
        assert_eq!(errs.count(), 2);
    }

    #[test]
    fn validate_collects_all_errors() {
        let form = PersonForm {
            surname: " ".into(),
            given_name: "x".repeat(101),
            gender: "X".into(),
            birth_year: "abc".into(),
            death_year: "3000".into(),
            ..Default::default()
        };
        let errs = validate(&form, d(2026, 12, 9)).unwrap_err();
        assert!(errs.surname.is_some());
        assert!(errs.given_name.is_some());
        assert!(errs.gender.is_some());
        assert!(errs.birthdate.is_some());
        assert!(errs.deathdate.is_some());
    }

    #[test]
    fn validate_name_counts_chars_not_bytes() {
        let today = d(2026, 12, 9);
        let ok = PersonForm {
            surname: "é".repeat(100),
            given_name: "  Ana ".into(),
            ..Default::default()
        };
        let p = validate(&ok, today).unwrap();
        assert_eq!(p.given_name, "Ana");
        let bad = PersonForm {
            surname: "é".repeat(101),
            given_name: "Ana".into(),
            ..Default::default()
        };
        assert!(validate(&bad, today).unwrap_err().surname.is_some());
    }

    /// Split a well-formed `YYYY[-MM[-DD]]` (or empty) string into form parts.
    fn split(date: &str) -> (String, String, String) {
        let mut it = date.split('-').map(str::to_owned);
        (
            it.next().unwrap_or_default(),
            it.next()
                .map(|m| m.trim_start_matches('0').to_owned())
                .unwrap_or_default(),
            it.next()
                .map(|d| d.trim_start_matches('0').to_owned())
                .unwrap_or_default(),
        )
    }

    fn dated_form(birth: &str, death: &str) -> PersonForm {
        let (birth_year, birth_month, birth_day) = split(birth);
        let (death_year, death_month, death_day) = split(death);
        PersonForm {
            surname: "S".into(),
            given_name: "G".into(),
            birth_year,
            birth_month,
            birth_day,
            death_year,
            death_month,
            death_day,
            ..Default::default()
        }
    }

    #[test]
    fn compose_date_cases() {
        let c = |y: &str, m: &str, d: &str| compose_date("Birthdate", y, m, d);
        let invalid = Err(format!("Birthdate {PartialDateError}."));
        // Y1-Y4: full, month only, year only, none.
        assert_eq!(c("1950", "2", "1"), Ok("1950-02-01".into()));
        assert_eq!(c(" 1950 ", "02", " 01 "), Ok("1950-02-01".into()));
        assert_eq!(c("1921", "4", ""), Ok("1921-04".into()));
        assert_eq!(c("1850", "", ""), Ok("1850".into()));
        assert_eq!(c("", "", ""), Ok(String::new()));
        assert_eq!(c(" ", " ", " "), Ok(String::new()));
        // Y5, Y6: structural errors.
        assert_eq!(
            c("1850", "", "12"),
            Err("Choose a month before a day.".into())
        );
        assert_eq!(c("", "4", ""), Err("Enter a year.".into()));
        assert_eq!(c("", "", "4"), Err("Enter a year.".into()));
        assert_eq!(c("", "4", "12"), Err("Enter a year.".into()));
        // Y7: shape is fine, the real-date check is left to PartialDate::parse.
        assert_eq!(c("1950", "2", "30"), Ok("1950-02-30".into()));
        assert!(PartialDate::parse("1950-02-30").is_err());
        // Y8: bad years. "0000" passes the shape and fails the year range in PartialDate::parse.
        for y in ["185", "abc", "18500", "1850-03", "+850", "１８５０"] {
            assert_eq!(c(y, "", ""), invalid, "{y:?}");
        }
        assert_eq!(c("0000", "", ""), Ok("0000".into()));
        assert!(PartialDate::parse("0000").is_err());
        // Y9: tampered selects.
        for (m, d) in [
            ("13", ""),
            ("0", ""),
            ("x", ""),
            ("+4", ""),
            ("-1", ""),
            ("4", "32"),
            ("4", "0"),
            ("4", "x"),
            ("99999999999", ""),
        ] {
            assert_eq!(c("1850", m, d), invalid, "{m:?} {d:?}");
        }
    }

    #[test]
    fn validate_date_parts() {
        let today = d(2026, 12, 9);
        let birth = |y: &str, m: &str, day: &str| PersonForm {
            surname: "S".into(),
            given_name: "G".into(),
            birth_year: y.into(),
            birth_month: m.into(),
            birth_day: day.into(),
            ..Default::default()
        };
        let ok = |f: PersonForm| {
            validate(&f, today)
                .unwrap()
                .birthdate
                .map(|d| d.to_string())
        };
        let err = |f: PersonForm| validate(&f, today).unwrap_err().birthdate.unwrap();
        assert_eq!(ok(birth("1950", "2", "1")).as_deref(), Some("1950-02-01"));
        assert_eq!(ok(birth("1921", "4", "")).as_deref(), Some("1921-04"));
        assert_eq!(ok(birth("1850", "", "")).as_deref(), Some("1850"));
        assert_eq!(ok(birth("", "", "")), None);
        assert_eq!(err(birth("1850", "", "12")), "Choose a month before a day.");
        assert_eq!(err(birth("", "4", "")), "Enter a year.");
        let invalid = format!("Birthdate {PartialDateError}.");
        assert_eq!(err(birth("1950", "2", "30")), invalid);
        assert_eq!(err(birth("0000", "", "")), invalid);
        assert_eq!(err(birth("1850", "13", "")), invalid);
        assert_eq!(
            err(birth("2027", "", "")),
            "Birthdate cannot be in the future."
        );
        assert_eq!(
            err(birth("2026", "12", "10")),
            "Birthdate cannot be in the future."
        );
    }

    #[test]
    fn form_parts_from_person() {
        let mut p = person("S", "G");
        p.birthdate = Some(PartialDate::YearMonth(1921, 4));
        p.deathdate = Some(PartialDate::Full(d(1990, 6, 3)));
        let f = PersonForm::from(&p);
        assert_eq!(
            (
                f.birth_year.as_str(),
                f.birth_month.as_str(),
                f.birth_day.as_str()
            ),
            ("1921", "4", "")
        );
        assert_eq!(
            (
                f.death_year.as_str(),
                f.death_month.as_str(),
                f.death_day.as_str()
            ),
            ("1990", "6", "3")
        );
        p.birthdate = Some(PartialDate::Year(42));
        p.deathdate = None;
        let f = PersonForm::from(&p);
        assert_eq!(
            (f.birth_year.as_str(), f.birth_month.as_str()),
            ("0042", "")
        );
        assert_eq!(
            (
                f.death_year.as_str(),
                f.death_month.as_str(),
                f.death_day.as_str()
            ),
            ("", "", "")
        );
        // Round trip through the composer.
        let errors = FieldErrors::default();
        let [birth, death] = f.date_inputs(&errors);
        assert_eq!(birth.preview(), Some(PartialDate::Year(42)));
        assert_eq!(death.preview(), None);
    }

    #[test]
    fn date_input_selection() {
        let errors = FieldErrors::default();
        let f = PersonForm {
            birth_year: "1921".into(),
            birth_month: "04".into(),
            birth_day: "9".into(),
            ..Default::default()
        };
        let [birth, death] = f.date_inputs(&errors);
        assert!(birth.month_is(&4) && !birth.month_is(&5));
        assert!(birth.day_is(&9) && !birth.day_is(&1));
        assert!(!death.month_is(&1) && !death.day_is(&1));
        assert_eq!(birth.preview(), Some(PartialDate::Full(d(1921, 4, 9))));
    }

    #[test]
    fn validate_date_ranges() {
        let today = d(2026, 12, 9);
        let form = |b: &str, de: &str| dated_form(b, de);
        assert!(validate(&form("2026", ""), today).is_ok());
        assert!(validate(&form("2026-12", ""), today).is_ok());
        assert!(validate(&form("2026-12-09", ""), today).is_ok());
        assert!(
            validate(&form("2026-12-10", ""), today)
                .unwrap_err()
                .birthdate
                .is_some()
        );
        assert!(
            validate(&form("2027", ""), today)
                .unwrap_err()
                .birthdate
                .is_some()
        );
        assert!(validate(&form("1850-05-10", "1850"), today).is_ok());
        assert!(
            validate(&form("1851", "1850-12"), today)
                .unwrap_err()
                .deathdate
                .is_some()
        );
        assert!(validate(&form("1950-01-01", "1950-01-01"), today).is_ok());
    }

    #[test]
    fn gender_codes_and_labels() {
        for (code, gender, label) in [
            ("M", Gender::Male, "Male"),
            ("F", Gender::Female, "Female"),
            ("U", Gender::Unknown, "Unknown"),
        ] {
            assert_eq!(Gender::from_code(code), Some(gender));
            assert_eq!(gender.code(), code);
            assert_eq!(gender.label(), label);
        }
        assert_eq!(Gender::default(), Gender::Unknown);
        assert_eq!(Gender::ALL.map(|g| g.code()), ["M", "F", "U"]);
        for bad in ["", "X", "Z", "m", "male", "Male", "O", " M"] {
            assert_eq!(Gender::from_code(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn validate_gender_values() {
        let today = d(2026, 12, 9);
        let form = |g: &str| PersonForm {
            surname: "S".into(),
            given_name: "G".into(),
            gender: g.into(),
            ..Default::default()
        };
        assert_eq!(validate(&form("M"), today).unwrap().gender, Gender::Male);
        assert_eq!(validate(&form("F"), today).unwrap().gender, Gender::Female);
        assert_eq!(validate(&form("U"), today).unwrap().gender, Gender::Unknown);
        assert_eq!(validate(&form(""), today).unwrap().gender, Gender::Unknown);
        for bad in ["X", "Z", "male", "Other", " M", "  "] {
            let errs = validate(&form(bad), today).unwrap_err();
            assert!(errs.gender.is_some(), "{bad:?}");
            assert_eq!(errs.count(), 1);
        }
    }

    #[test]
    fn form_gender_checked() {
        let form = |g: &str| PersonForm {
            gender: g.into(),
            ..Default::default()
        };
        assert!(form("").gender_checked(&Gender::Unknown));
        assert!(!form("").gender_checked(&Gender::Male));
        assert!(form("F").gender_checked(&Gender::Female));
        assert!(!form("F").gender_checked(&Gender::Unknown));
        assert!(Gender::ALL.iter().all(|g| !form("X").gender_checked(g)));
    }
}
