use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::blocking::Client;
use reqwest::header::RETRY_AFTER;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

pub const DEFAULT_MAX_REQUESTS: usize = 30;
pub const DEFAULT_TIMEOUT_SECS: u64 = 15;
pub const DEFAULT_MIN_DELAY_MS: u64 = 1_000;
pub const MAX_RETRY_AFTER_SECS: u64 = 30;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormasiRecord {
    pub jabatan: String,
    pub instansi: String,
    #[serde(default)]
    pub pendidikan: Option<Vec<String>>,
    #[serde(default)]
    pub lokasi: Option<String>,
    #[serde(default)]
    pub kebutuhan: Option<u64>,
    #[serde(default)]
    pub id_formasi: Option<String>,
    #[serde(default)]
    pub url_detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchFilter {
    Pendidikan(String),
    Jabatan(String),
}

impl SearchFilter {
    pub fn from_options(
        pendidikan: Option<String>,
        jabatan: Option<String>,
    ) -> Result<Self, String> {
        match (pendidikan, jabatan) {
            (Some(_), Some(_)) => Err(
                "Pilih tepat satu filter: gunakan --pendidikan atau --jabatan, bukan keduanya."
                    .to_string(),
            ),
            (None, None) => Err(
                "Satu filter wajib diisi: gunakan --pendidikan <NAMA> atau --jabatan <NAMA>."
                    .to_string(),
            ),
            (Some(raw), None) => {
                let normalized = normalize_text(&raw);
                if normalized.is_empty() {
                    return Err(
                        "Nilai --pendidikan tidak boleh kosong atau hanya berisi spasi."
                            .to_string(),
                    );
                }
                Ok(Self::Pendidikan(normalized))
            }
            (None, Some(raw)) => {
                let normalized = normalize_text(&raw);
                if normalized.is_empty() {
                    return Err(
                        "Nilai --jabatan tidak boleh kosong atau hanya berisi spasi.".to_string(),
                    );
                }
                Ok(Self::Jabatan(normalized))
            }
        }
    }

    pub fn matches(&self, record: &FormasiRecord) -> bool {
        match self {
            Self::Pendidikan(needle) => record.pendidikan.as_ref().is_some_and(|items| {
                items
                    .iter()
                    .any(|item| normalize_text(item).contains(needle.as_str()))
            }),
            Self::Jabatan(needle) => normalize_text(&record.jabatan).contains(needle.as_str()),
        }
    }
}

pub fn normalize_text(input: &str) -> String {
    input
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[derive(Debug, Clone)]
pub enum DataSource {
    Live,
    Fixture(PathBuf),
    StubHttp(String),
}

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub max_requests: usize,
    pub timeout: Duration,
    pub min_delay: Duration,
    pub max_retry_after: Duration,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            max_requests: DEFAULT_MAX_REQUESTS,
            timeout: Duration::from_secs(DEFAULT_TIMEOUT_SECS),
            min_delay: Duration::from_millis(DEFAULT_MIN_DELAY_MS),
            max_retry_after: Duration::from_secs(MAX_RETRY_AFTER_SECS),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    LiveSourceUnavailable,
    AccessDenied { status: u16, detail: String },
    RateLimited { detail: String },
    BudgetExceeded { max_requests: usize },
    FormatChanged { detail: String },
    PaginationError { detail: String },
    Network { is_timeout: bool, detail: String },
    HttpError { status: u16, detail: String },
    FixtureIo { path: String, detail: String },
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LiveSourceUnavailable => write!(
                f,
                "[SUMBER LIVE BELUM TERVERIFIKASI] Integrasi live ke portal SSCASN dinonaktifkan \
                 karena verifikasi sumber pada 2 Desember 2026 menunjukkan backend \
                 https://api-rekrutmen.bkn.go.id menolak akses otomatis \
                 (HTTP 403: \"bot access not allowed\"), dan kontrak endpoint serta filter \
                 kualifikasi pendidikan yang diizinkan belum dapat dipastikan. \
                 Gunakan --fixture <PATH> untuk pengujian offline dengan fixture sintetis \
                 atau --stub-url <URL> untuk server stub lokal."
            ),
            Self::AccessDenied { status, detail } => write!(
                f,
                "[AKSES DITOLAK] Server menolak permintaan (HTTP {status}): {detail}. \
                 Proses dihentikan tanpa retry; pastikan akses otomatis ke sumber data diizinkan."
            ),
            Self::RateLimited { detail } => write!(
                f,
                "[BATAS LAJU / HTTP 429] {detail}. Tunggu beberapa saat sebelum mencoba lagi."
            ),
            Self::BudgetExceeded { max_requests } => write!(
                f,
                "[BATAS REQUEST TERCAPAI] Batas maksimal {max_requests} request per proses \
                 tercapai sebelum halaman terakhir selesai diambil. Hasil parsial tidak diterbitkan."
            ),
            Self::FormatChanged { detail } => write!(
                f,
                "[PERUBAHAN FORMAT RESPONS] Format data dari sumber tidak sesuai kontrak: \
                 {detail}. Periksa pembaruan skema sumber data."
            ),
            Self::PaginationError { detail } => write!(
                f,
                "[KEGAGALAN PAGINATION] Pengambilan halaman tidak dapat dilanjutkan dengan aman: \
                 {detail}. Hasil parsial tidak diterbitkan."
            ),
            Self::Network { is_timeout, detail } => {
                if *is_timeout {
                    write!(
                        f,
                        "[KEGAGALAN JARINGAN / TIMEOUT] Permintaan ke sumber melebihi batas waktu: \
                         {detail}. Periksa koneksi atau coba lagi nanti."
                    )
                } else {
                    write!(
                        f,
                        "[KEGAGALAN JARINGAN] Gagal menghubungi sumber data: {detail}. \
                         Periksa konektivitas jaringan dan URL tujuan."
                    )
                }
            }
            Self::HttpError { status, detail } => write!(
                f,
                "[KESALAHAN HTTP] Sumber mengembalikan status HTTP {status}: {detail}."
            ),
            Self::FixtureIo { path, detail } => write!(
                f,
                "[KESALAHAN FIXTURE] Gagal membaca berkas fixture '{path}': {detail}."
            ),
        }
    }
}

impl std::error::Error for SourceError {}

#[derive(Debug, Clone, Deserialize)]
pub struct PageMeta {
    pub page: u32,
    pub has_more: bool,
    #[serde(default)]
    pub next_cursor: Option<String>,
    #[serde(default)]
    pub total_records: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PageResponse {
    pub meta: PageMeta,
    pub data: Vec<FormasiRecord>,
}

#[derive(Debug, Clone, Deserialize)]
struct FixtureDataset {
    source_status: String,
    pages: Vec<PageResponse>,
}

pub fn search_formasi(
    filter: &SearchFilter,
    source: &DataSource,
    config: &ClientConfig,
) -> Result<Vec<FormasiRecord>, SourceError> {
    match source {
        DataSource::Live => Err(SourceError::LiveSourceUnavailable),
        DataSource::Fixture(path) => search_from_fixture(path, filter, config),
        DataSource::StubHttp(base_url) => search_from_stub_http(base_url, filter, config),
    }
}

fn search_from_fixture(
    path: &Path,
    filter: &SearchFilter,
    config: &ClientConfig,
) -> Result<Vec<FormasiRecord>, SourceError> {
    let raw = fs::read_to_string(path).map_err(|err| SourceError::FixtureIo {
        path: path.display().to_string(),
        detail: err.to_string(),
    })?;

    let dataset: FixtureDataset =
        serde_json::from_str(&raw).map_err(|err| SourceError::FormatChanged {
            detail: format!("JSON fixture tidak valid: {err}"),
        })?;

    if dataset.source_status.trim().is_empty() {
        return Err(SourceError::FormatChanged {
            detail: "Field source_status pada fixture tidak boleh kosong".to_string(),
        });
    }

    if dataset.pages.is_empty() {
        return Err(SourceError::FormatChanged {
            detail: "Fixture harus memuat minimal satu halaman respons".to_string(),
        });
    }

    let mut page_index = 0usize;
    let pages = dataset.pages;

    collect_pages(filter, config, |_cursor, requests_used| {
        *requests_used += 1;
        if page_index >= pages.len() {
            return Err(SourceError::PaginationError {
                detail: "Halaman lanjutan diminta tetapi fixture berhenti sebelum halaman terakhir."
                    .to_string(),
            });
        }
        let page = pages[page_index].clone();
        page_index += 1;
        Ok(page)
    })
}

fn search_from_stub_http(
    base_url: &str,
    filter: &SearchFilter,
    config: &ClientConfig,
) -> Result<Vec<FormasiRecord>, SourceError> {
    let client = Client::builder()
        .timeout(config.timeout)
        .user_agent("sscasn-formasi/0.1.0")
        .build()
        .map_err(|err| SourceError::Network {
            is_timeout: false,
            detail: format!("Gagal menginisialisasi HTTP client: {err}"),
        })?;

    let mut last_request_at: Option<Instant> = None;

    collect_pages(filter, config, |cursor, requests_used| {
        fetch_http_page(
            &client,
            base_url,
            cursor,
            config,
            requests_used,
            &mut last_request_at,
        )
    })
}

fn fetch_http_page(
    client: &Client,
    base_url: &str,
    cursor: Option<&str>,
    config: &ClientConfig,
    requests_used: &mut usize,
    last_request_at: &mut Option<Instant>,
) -> Result<PageResponse, SourceError> {
    let url = build_page_url(base_url, cursor)?;
    let mut retried_429 = false;

    loop {
        if *requests_used >= config.max_requests {
            return Err(SourceError::BudgetExceeded {
                max_requests: config.max_requests,
            });
        }

        if let Some(previous) = *last_request_at {
            let elapsed = previous.elapsed();
            if elapsed < config.min_delay {
                thread::sleep(config.min_delay - elapsed);
            }
        }

        *requests_used += 1;
        *last_request_at = Some(Instant::now());

        let response = client.get(url.clone()).send().map_err(|err| {
            let is_timeout = err.is_timeout();
            SourceError::Network {
                is_timeout,
                detail: err.to_string(),
            }
        })?;

        let status = response.status();

        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            let body = response.text().unwrap_or_default();
            return Err(SourceError::AccessDenied {
                status: status.as_u16(),
                detail: summarize_body(&body),
            });
        }

        if status == StatusCode::TOO_MANY_REQUESTS {
            if retried_429 {
                return Err(SourceError::RateLimited {
                    detail: "Server tetap mengembalikan HTTP 429 setelah satu kali retry"
                        .to_string(),
                });
            }

            let retry_after_header = response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| SourceError::RateLimited {
                    detail: "HTTP 429 diterima tanpa header Retry-After yang valid".to_string(),
                })?;

            let wait = parse_retry_after(retry_after_header, SystemTime::now()).ok_or_else(
                || SourceError::RateLimited {
                    detail: format!(
                        "Header Retry-After tidak valid pada HTTP 429: '{retry_after_header}'"
                    ),
                },
            )?;

            if wait > config.max_retry_after {
                return Err(SourceError::RateLimited {
                    detail: format!(
                        "Waktu tunggu Retry-After ({} detik) melebihi batas maksimal {} detik",
                        wait.as_secs(),
                        config.max_retry_after.as_secs()
                    ),
                });
            }

            if *requests_used >= config.max_requests {
                return Err(SourceError::BudgetExceeded {
                    max_requests: config.max_requests,
                });
            }

            if !wait.is_zero() {
                thread::sleep(wait);
            }
            retried_429 = true;
            continue;
        }

        if !status.is_success() {
            let body = response.text().unwrap_or_default();
            return Err(SourceError::HttpError {
                status: status.as_u16(),
                detail: summarize_body(&body),
            });
        }

        let body = response.text().map_err(|err| SourceError::Network {
            is_timeout: err.is_timeout(),
            detail: format!("Gagal membaca body respons HTTP: {err}"),
        })?;

        let parsed: PageResponse =
            serde_json::from_str(&body).map_err(|err| SourceError::FormatChanged {
                detail: format!("Body respons bukan JSON halaman formasi yang valid: {err}"),
            })?;

        return Ok(parsed);
    }
}

fn collect_pages<F>(
    filter: &SearchFilter,
    config: &ClientConfig,
    mut fetch_page: F,
) -> Result<Vec<FormasiRecord>, SourceError>
where
    F: FnMut(Option<&str>, &mut usize) -> Result<PageResponse, SourceError>,
{
    let mut requests_used = 0usize;
    let mut cursor: Option<String> = None;
    let mut seen_cursors: HashSet<String> = HashSet::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut results: Vec<FormasiRecord> = Vec::new();
    let mut expected_page = 1u32;

    loop {
        if requests_used >= config.max_requests {
            return Err(SourceError::BudgetExceeded {
                max_requests: config.max_requests,
            });
        }

        let page = fetch_page(cursor.as_deref(), &mut requests_used)?;
        let next_cursor = validate_page(&page, expected_page)?;

        for record in page.data {
            let is_duplicate = record
                .id_formasi
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_some_and(|id| !seen_ids.insert(id.to_string()));
            if is_duplicate {
                continue;
            }

            if filter.matches(&record) {
                results.push(record);
            }
        }

        if !page.meta.has_more {
            break;
        }

        let next = next_cursor.ok_or_else(|| SourceError::FormatChanged {
            detail: "meta.has_more bernilai true tetapi meta.next_cursor kosong".to_string(),
        })?;

        if !seen_cursors.insert(next.clone()) {
            return Err(SourceError::PaginationError {
                detail: format!("Cursor pagination '{next}' berulang pada halaman {expected_page}"),
            });
        }

        cursor = Some(next);
        expected_page = expected_page.saturating_add(1);
    }

    Ok(results)
}

fn validate_page(page: &PageResponse, expected_page: u32) -> Result<Option<String>, SourceError> {
    if page.meta.page == 0 {
        return Err(SourceError::FormatChanged {
            detail: "meta.page harus bernilai >= 1".to_string(),
        });
    }

    if page.meta.page != expected_page {
        return Err(SourceError::PaginationError {
            detail: format!(
                "Nomor halaman tidak berurutan: diharapkan {}, diterima {}",
                expected_page, page.meta.page
            ),
        });
    }

    if page
        .meta
        .total_records
        .is_some_and(|total| (page.data.len() as u64) > total)
    {
        return Err(SourceError::FormatChanged {
            detail: format!(
                "Jumlah data pada halaman ({}) melebihi meta.total_records",
                page.data.len()
            ),
        });
    }

    let normalized_cursor = page
        .meta
        .next_cursor
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    if page.meta.has_more && normalized_cursor.is_none() {
        return Err(SourceError::FormatChanged {
            detail: "meta.has_more bernilai true tetapi meta.next_cursor kosong".to_string(),
        });
    }

    if !page.meta.has_more && normalized_cursor.is_some() {
        return Err(SourceError::FormatChanged {
            detail: "meta.has_more bernilai false tetapi meta.next_cursor masih terisi".to_string(),
        });
    }

    for (idx, record) in page.data.iter().enumerate() {
        if record.jabatan.trim().is_empty() {
            return Err(SourceError::FormatChanged {
                detail: format!(
                    "Field wajib 'jabatan' kosong pada halaman {}, indeks {}",
                    page.meta.page, idx
                ),
            });
        }
        if record.instansi.trim().is_empty() {
            return Err(SourceError::FormatChanged {
                detail: format!(
                    "Field wajib 'instansi' kosong pada halaman {}, indeks {}",
                    page.meta.page, idx
                ),
            });
        }
    }

    Ok(normalized_cursor)
}

fn build_page_url(base_url: &str, cursor: Option<&str>) -> Result<reqwest::Url, SourceError> {
    let trimmed = base_url.trim_end_matches('/');
    let raw = format!("{trimmed}/formasi");
    let mut url = reqwest::Url::parse(&raw).map_err(|err| SourceError::Network {
        is_timeout: false,
        detail: format!("URL sumber tidak valid '{base_url}': {err}"),
    })?;

    if let Some(c) = cursor {
        url.query_pairs_mut().append_pair("cursor", c);
    }

    Ok(url)
}

fn summarize_body(body: &str) -> String {
    let compact = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        return "tanpa pesan respons".to_string();
    }
    if compact.chars().count() > 200 {
        let truncated: String = compact.chars().take(200).collect();
        format!("{truncated}...")
    } else {
        compact
    }
}

pub fn parse_retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(seconds) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }

    let target_unix = parse_imf_fixdate(trimmed)?;
    let now_unix = i64::try_from(now.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    if target_unix <= now_unix {
        Some(Duration::from_secs(0))
    } else {
        Some(Duration::from_secs((target_unix - now_unix) as u64))
    }
}

fn parse_imf_fixdate(input: &str) -> Option<i64> {
    // Format RFC 9110: "Wed, 02 Dec 2026 03:00:10 GMT"
    let (weekday, rest) = input.split_once(", ")?;
    if !matches!(weekday, "Mon" | "Tue" | "Wed" | "Thu" | "Fri" | "Sat" | "Sun") {
        return None;
    }

    let parts: Vec<&str> = rest.split_ascii_whitespace().collect();
    if parts.len() != 5 || parts[4] != "GMT" {
        return None;
    }

    let day: u32 = parts[0].parse().ok()?;
    let month: u32 = match parts[1] {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[2].parse().ok()?;
    if year < 1970 || day == 0 || day > days_in_month(year, month) {
        return None;
    }

    let time_parts: Vec<&str> = parts[3].split(':').collect();
    if time_parts.len() != 3 {
        return None;
    }
    let hour: i64 = time_parts[0].parse().ok()?;
    let minute: i64 = time_parts[1].parse().ok()?;
    let second: i64 = time_parts[2].parse().ok()?;
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) || !(0..=59).contains(&second) {
        return None;
    }

    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let is_leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
            if is_leap {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_record(
        jabatan: &str,
        instansi: &str,
        pendidikan: Option<Vec<&str>>,
        id_formasi: Option<&str>,
    ) -> FormasiRecord {
        FormasiRecord {
            jabatan: jabatan.to_string(),
            instansi: instansi.to_string(),
            pendidikan: pendidikan.map(|items| items.into_iter().map(ToOwned::to_owned).collect()),
            lokasi: Some("Jakarta Pusat".to_string()),
            kebutuhan: Some(2),
            id_formasi: id_formasi.map(ToOwned::to_owned),
            url_detail: None,
        }
    }

    #[test]
    fn normalize_collapses_whitespace_and_lowercases() {
        assert_eq!(
            normalize_text("  S-1   Teknik\tInformatika \n "),
            "s-1 teknik informatika"
        );
    }

    #[test]
    fn filter_validation_rejects_empty_missing_and_both() {
        assert!(SearchFilter::from_options(None, None).is_err());
        let both = SearchFilter::from_options(Some("S-1 TI".into()), Some("Pranata".into()));
        assert!(both.is_err());
        assert!(SearchFilter::from_options(Some("   \t ".into()), None).is_err());
        assert!(SearchFilter::from_options(None, Some("".into())).is_err());
    }

    #[test]
    fn matching_is_case_and_whitespace_insensitive() {
        let rec = sample_record(
            "Pranata   Komputer Ahli Pertama",
            "Badan Kepegawaian Negara",
            Some(vec!["S-1 Teknik Informatika", "S-1 Sistem Informasi"]),
            Some("FRM-1"),
        );

        let by_edu = SearchFilter::from_options(Some("  s-1   teknik informatika ".into()), None)
            .expect("valid pendidikan filter");
        let by_job = SearchFilter::from_options(None, Some("PRANATA   komputer".into()))
            .expect("valid jabatan filter");

        assert!(by_edu.matches(&rec));
        assert!(by_job.matches(&rec));
    }

    #[test]
    fn pendidikan_filter_does_not_match_when_pendidikan_is_null() {
        let rec = sample_record("Pranata Komputer", "BKN", None, Some("FRM-2"));
        let by_edu = SearchFilter::from_options(Some("S-1 Teknik Informatika".into()), None)
            .expect("valid filter");
        assert!(!by_edu.matches(&rec));
    }

    #[test]
    fn live_mode_returns_clear_unverified_error() {
        let filter =
            SearchFilter::from_options(None, Some("Pranata Komputer".into())).expect("valid");
        let err = search_formasi(&filter, &DataSource::Live, &ClientConfig::default())
            .expect_err("live mode must fail while source is unverified");
        assert_eq!(err, SourceError::LiveSourceUnavailable);
        let msg = err.to_string();
        assert!(msg.contains("HTTP 403"));
        assert!(msg.contains("--fixture"));
    }

    #[test]
    fn parse_retry_after_handles_seconds_and_http_date() {
        // 2026-12-02 03:00:00 GMT
        let now = UNIX_EPOCH + Duration::from_secs(1_796_180_400);
        assert_eq!(parse_retry_after("12", now), Some(Duration::from_secs(12)));
        assert_eq!(
            parse_retry_after("Wed, 02 Dec 2026 03:00:15 GMT", now),
            Some(Duration::from_secs(15))
        );
        assert_eq!(
            parse_retry_after("Wed, 02 Dec 2026 02:59:50 GMT", now),
            Some(Duration::from_secs(0))
        );
        assert_eq!(parse_retry_after("not-a-date", now), None);
        assert_eq!(parse_retry_after("-5", now), None);
    }

    #[test]
    fn pagination_deduplicates_verified_ids_but_keeps_distinct_same_jabatan() {
        let filter =
            SearchFilter::from_options(None, Some("Pranata Komputer".into())).expect("valid");
        let config = ClientConfig::default();

        let pages = [
            PageResponse {
                meta: PageMeta {
                    page: 1,
                    has_more: true,
                    next_cursor: Some("c2".to_string()),
                    total_records: Some(3),
                },
                data: vec![
                    sample_record("Pranata Komputer", "BKN", None, Some("ID-1")),
                    sample_record("Pranata Komputer", "Kemenkeu", None, Some("ID-2")),
                ],
            },
            PageResponse {
                meta: PageMeta {
                    page: 2,
                    has_more: false,
                    next_cursor: None,
                    total_records: Some(3),
                },
                data: vec![
                    sample_record("Pranata Komputer", "Kemenkeu", None, Some("ID-2")),
                    sample_record("Pranata Komputer", "Kemendikbud", None, Some("ID-3")),
                ],
            },
        ];

        let mut idx = 0usize;
        let records = collect_pages(&filter, &config, |_cursor, requests| {
            *requests += 1;
            let page = pages[idx].clone();
            idx += 1;
            Ok(page)
        })
        .expect("pagination should succeed");

        assert_eq!(records.len(), 3);
        assert_eq!(records[0].id_formasi.as_deref(), Some("ID-1"));
        assert_eq!(records[1].id_formasi.as_deref(), Some("ID-2"));
        assert_eq!(records[2].id_formasi.as_deref(), Some("ID-3"));
    }

    #[test]
    fn pagination_detects_repeated_cursor_and_budget_exhaustion() {
        let filter =
            SearchFilter::from_options(None, Some("Pranata Komputer".into())).expect("valid");

        let mut step = 0u32;
        let err = collect_pages(&filter, &ClientConfig::default(), |_cursor, requests| {
            *requests += 1;
            step += 1;
            Ok(PageResponse {
                meta: PageMeta {
                    page: step,
                    has_more: true,
                    next_cursor: Some("loop-cursor".to_string()),
                    total_records: None,
                },
                data: vec![],
            })
        })
        .expect_err("must detect repeated cursor");
        assert!(matches!(err, SourceError::PaginationError { .. }));

        let small_budget = ClientConfig {
            max_requests: 1,
            ..ClientConfig::default()
        };
        let err = collect_pages(&filter, &small_budget, |_cursor, requests| {
            *requests += 1;
            Ok(PageResponse {
                meta: PageMeta {
                    page: 1,
                    has_more: true,
                    next_cursor: Some("next".to_string()),
                    total_records: None,
                },
                data: vec![],
            })
        })
        .expect_err("must fail when budget exhausted before last page");
        assert_eq!(err, SourceError::BudgetExceeded { max_requests: 1 });
    }
}
