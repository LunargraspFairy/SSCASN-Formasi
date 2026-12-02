mod sscasn;

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, ValueEnum};

use crate::sscasn::{
    search_formasi, ClientConfig, DataSource, FormasiRecord, SearchFilter, DEFAULT_MAX_REQUESTS,
    DEFAULT_MIN_DELAY_MS, DEFAULT_TIMEOUT_SECS, MAX_RETRY_AFTER_SECS,
};

const EXIT_SUCCESS: u8 = 0;
const EXIT_RUNTIME_ERROR: u8 = 1;
const EXIT_ARG_ERROR: u8 = 2;

const CSV_HEADERS: [&str; 7] = [
    "jabatan",
    "instansi",
    "pendidikan",
    "lokasi",
    "kebutuhan",
    "id_formasi",
    "url_detail",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum OutputFormat {
    Json,
    Csv,
}

#[derive(Debug, Parser)]
#[command(
    name = "sscasn-formasi",
    version,
    about = "Cari formasi publik SSCASN berdasarkan nama kualifikasi pendidikan atau jabatan."
)]
struct Cli {
    /// Nama kualifikasi pendidikan yang dicari (substring, abaikan kapitalisasi & spasi berlebih)
    #[arg(long, value_name = "NAMA")]
    pendidikan: Option<String>,

    /// Nama jabatan yang dicari (substring, abaikan kapitalisasi & spasi berlebih)
    #[arg(long, value_name = "NAMA")]
    jabatan: Option<String>,

    /// Format keluaran data (default: json)
    #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
    format: OutputFormat,

    /// Jalankan secara offline menggunakan berkas fixture JSON sintetis
    #[arg(long, value_name = "PATH", conflicts_with = "stub_url")]
    fixture: Option<PathBuf>,

    /// URL dasar server stub HTTP lokal untuk pengujian pagination/HTTP
    #[arg(long, value_name = "URL", conflicts_with = "fixture")]
    stub_url: Option<String>,

    /// Batas maksimal request per proses (termasuk lookup & retry)
    #[arg(long, default_value_t = DEFAULT_MAX_REQUESTS)]
    max_requests: usize,

    /// Timeout per permintaan HTTP dalam detik
    #[arg(long, default_value_t = DEFAULT_TIMEOUT_SECS)]
    timeout_secs: u64,

    /// Jeda minimal antarpanggilan HTTP dalam milidetik
    #[arg(long, default_value_t = DEFAULT_MIN_DELAY_MS)]
    min_delay_ms: u64,
}

fn main() -> ExitCode {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let code = run(std::env::args_os(), &mut stdout, &mut stderr);
    ExitCode::from(code)
}

fn run<I, T, WOut, WErr>(args: I, stdout: &mut WOut, stderr: &mut WErr) -> u8
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
    WOut: Write,
    WErr: Write,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(err) => {
            let exit_code = u8::try_from(err.exit_code()).unwrap_or(EXIT_ARG_ERROR);
            if err.use_stderr() {
                let _ = write!(stderr, "{err}");
            } else {
                let _ = write!(stdout, "{err}");
            }
            return exit_code;
        }
    };

    let filter = match SearchFilter::from_options(cli.pendidikan, cli.jabatan) {
        Ok(filter) => filter,
        Err(msg) => {
            let _ = writeln!(stderr, "[ARGUMEN TIDAK VALID] {msg}");
            return EXIT_ARG_ERROR;
        }
    };

    if cli.max_requests == 0 {
        let _ = writeln!(
            stderr,
            "[ARGUMEN TIDAK VALID] Nilai --max-requests harus minimal 1."
        );
        return EXIT_ARG_ERROR;
    }

    if cli.timeout_secs == 0 {
        let _ = writeln!(
            stderr,
            "[ARGUMEN TIDAK VALID] Nilai --timeout-secs harus minimal 1."
        );
        return EXIT_ARG_ERROR;
    }

    let source = if let Some(path) = cli.fixture {
        DataSource::Fixture(path)
    } else if let Some(url) = cli.stub_url {
        let trimmed = url.trim();
        if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
            let _ = writeln!(
                stderr,
                "[ARGUMEN TIDAK VALID] Nilai --stub-url harus diawali http:// atau https://."
            );
            return EXIT_ARG_ERROR;
        }
        DataSource::StubHttp(trimmed.to_string())
    } else {
        DataSource::Live
    };

    let config = ClientConfig {
        max_requests: cli.max_requests,
        timeout: Duration::from_secs(cli.timeout_secs),
        min_delay: Duration::from_millis(cli.min_delay_ms),
        max_retry_after: Duration::from_secs(MAX_RETRY_AFTER_SECS),
    };

    let records = match search_formasi(&filter, &source, &config) {
        Ok(records) => records,
        Err(err) => {
            let _ = writeln!(stderr, "{err}");
            return EXIT_RUNTIME_ERROR;
        }
    };

    let mut buffer = Vec::new();
    let serialize_result = match cli.format {
        OutputFormat::Json => write_json(&records, &mut buffer),
        OutputFormat::Csv => write_csv(&records, &mut buffer),
    };

    if let Err(err) = serialize_result {
        let _ = writeln!(stderr, "[KESALAHAN OUTPUT] Gagal memformat hasil: {err}");
        return EXIT_RUNTIME_ERROR;
    }

    if let Err(err) = stdout.write_all(&buffer).and_then(|()| stdout.flush()) {
        let _ = writeln!(
            stderr,
            "[KESALAHAN OUTPUT] Gagal menulis hasil ke stdout: {err}"
        );
        return EXIT_RUNTIME_ERROR;
    }

    EXIT_SUCCESS
}

fn write_json<W: Write>(records: &[FormasiRecord], writer: &mut W) -> Result<(), String> {
    serde_json::to_writer_pretty(&mut *writer, records).map_err(|err| err.to_string())?;
    writer.write_all(b"\n").map_err(|err| err.to_string())
}

fn write_csv<W: Write>(records: &[FormasiRecord], writer: &mut W) -> Result<(), String> {
    let mut csv_writer = csv::Writer::from_writer(writer);
    csv_writer
        .write_record(CSV_HEADERS)
        .map_err(|err| err.to_string())?;

    for record in records {
        let pendidikan_cell = match &record.pendidikan {
            Some(items) => {
                let json = serde_json::to_string(items).map_err(|err| err.to_string())?;
                sanitize_csv_cell(&json)
            }
            None => String::new(),
        };

        let lokasi_cell = record
            .lokasi
            .as_deref()
            .map(sanitize_csv_cell)
            .unwrap_or_default();
        let kebutuhan_cell = record
            .kebutuhan
            .map(|count| count.to_string())
            .unwrap_or_default();
        let id_cell = record
            .id_formasi
            .as_deref()
            .map(sanitize_csv_cell)
            .unwrap_or_default();
        let url_cell = record
            .url_detail
            .as_deref()
            .map(sanitize_csv_cell)
            .unwrap_or_default();

        csv_writer
            .write_record([
                sanitize_csv_cell(&record.jabatan),
                sanitize_csv_cell(&record.instansi),
                pendidikan_cell,
                lokasi_cell,
                kebutuhan_cell,
                id_cell,
                url_cell,
            ])
            .map_err(|err| err.to_string())?;
    }

    csv_writer.flush().map_err(|err| err.to_string())
}

fn sanitize_csv_cell(value: &str) -> String {
    if is_spreadsheet_formula(value) {
        format!("'{value}")
    } else {
        value.to_string()
    }
}

fn is_spreadsheet_formula(value: &str) -> bool {
    if matches!(
        value.as_bytes().first(),
        Some(b'=' | b'+' | b'-' | b'@' | b'\t' | b'\r')
    ) {
        return true;
    }
    let trimmed = value.trim_start_matches([' ', '\t', '\r', '\n']);
    matches!(trimmed.as_bytes().first(), Some(b'=' | b'+' | b'-' | b'@'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_escapes_special_chars_and_sanitizes_formulas_while_json_keeps_raw_text() {
        let records = vec![FormasiRecord {
            jabatan: "=Pranata Komputer, \"Ahli\"\nPertama".to_string(),
            instansi: "+Badan Kepegawaian Negara".to_string(),
            pendidikan: Some(vec!["S-1 Teknik Informatika".to_string()]),
            lokasi: Some("-Unit Kerja @Pusat".to_string()),
            kebutuhan: Some(3),
            id_formasi: Some("@FRM-001".to_string()),
            url_detail: Some("  =HYPERLINK(\"https://example.invalid\")".to_string()),
        }];

        let mut json_buf = Vec::new();
        write_json(&records, &mut json_buf).expect("json write should succeed");
        let parsed: Vec<FormasiRecord> =
            serde_json::from_slice(&json_buf).expect("json output must be valid");
        assert_eq!(parsed, records);
        assert_eq!(parsed[0].jabatan, "=Pranata Komputer, \"Ahli\"\nPertama");

        let mut csv_buf = Vec::new();
        write_csv(&records, &mut csv_buf).expect("csv write should succeed");

        let mut reader = csv::Reader::from_reader(csv_buf.as_slice());
        let headers = reader.headers().expect("csv headers").clone();
        assert_eq!(headers.iter().collect::<Vec<_>>(), CSV_HEADERS.to_vec());

        let rows: Vec<csv::StringRecord> = reader
            .records()
            .collect::<Result<Vec<_>, _>>()
            .expect("csv rows should parse cleanly");
        assert_eq!(rows.len(), 1);
        assert_eq!(&rows[0][0], "'=Pranata Komputer, \"Ahli\"\nPertama");
        assert_eq!(&rows[0][1], "'+Badan Kepegawaian Negara");
        assert_eq!(&rows[0][2], "[\"S-1 Teknik Informatika\"]");
        assert_eq!(&rows[0][3], "'-Unit Kerja @Pusat");
        assert_eq!(&rows[0][4], "3");
        assert_eq!(&rows[0][5], "'@FRM-001");
        assert_eq!(&rows[0][6], "'  =HYPERLINK(\"https://example.invalid\")");
    }

    #[test]
    fn empty_results_emit_valid_json_array_and_header_only_csv() {
        let mut json_buf = Vec::new();
        write_json(&[], &mut json_buf).expect("empty json");
        assert_eq!(String::from_utf8(json_buf).expect("utf8").trim(), "[]");

        let mut csv_buf = Vec::new();
        write_csv(&[], &mut csv_buf).expect("empty csv");
        assert_eq!(
            String::from_utf8(csv_buf).expect("utf8"),
            "jabatan,instansi,pendidikan,lokasi,kebutuhan,id_formasi,url_detail\n"
        );
    }

    #[test]
    fn optional_null_fields_serialize_as_null_in_json_and_empty_cells_in_csv() {
        let records = vec![FormasiRecord {
            jabatan: "Analis Kebijakan".to_string(),
            instansi: "Kementerian Keuangan".to_string(),
            pendidikan: None,
            lokasi: None,
            kebutuhan: None,
            id_formasi: None,
            url_detail: None,
        }];

        let mut json_buf = Vec::new();
        write_json(&records, &mut json_buf).expect("json");
        let val: serde_json::Value = serde_json::from_slice(&json_buf).expect("valid json");
        assert!(val[0]["pendidikan"].is_null());
        assert!(val[0]["lokasi"].is_null());
        assert!(val[0]["kebutuhan"].is_null());
        assert!(val[0]["id_formasi"].is_null());
        assert!(val[0]["url_detail"].is_null());

        let mut csv_buf = Vec::new();
        write_csv(&records, &mut csv_buf).expect("csv");
        let mut reader = csv::Reader::from_reader(csv_buf.as_slice());
        let row = reader
            .records()
            .next()
            .expect("one row")
            .expect("valid row");
        assert_eq!(&row[0], "Analis Kebijakan");
        assert_eq!(&row[1], "Kementerian Keuangan");
        assert_eq!(&row[2], "");
        assert_eq!(&row[3], "");
        assert_eq!(&row[4], "");
        assert_eq!(&row[5], "");
        assert_eq!(&row[6], "");
    }

    #[test]
    fn run_returns_exit_code_2_for_invalid_arguments_before_source_access() {
        let cases: &[&[&str]] = &[
            &["sscasn-formasi"],
            &[
                "sscasn-formasi",
                "--pendidikan",
                "S-1 Teknik Informatika",
                "--jabatan",
                "Pranata Komputer",
            ],
            &["sscasn-formasi", "--pendidikan", "   "],
            &["sscasn-formasi", "--jabatan", ""],
            &[
                "sscasn-formasi",
                "--jabatan",
                "Pranata Komputer",
                "--max-requests",
                "0",
            ],
            &[
                "sscasn-formasi",
                "--jabatan",
                "Pranata Komputer",
                "--stub-url",
                "ftp://localhost:9999",
            ],
        ];

        for args in cases {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = run(*args, &mut stdout, &mut stderr);
            assert_eq!(code, EXIT_ARG_ERROR, "unexpected code for args {args:?}");
            assert!(stdout.is_empty(), "stdout must be empty for args {args:?}");
            assert!(
                !stderr.is_empty(),
                "stderr must explain error for args {args:?}"
            );
        }
    }
}
