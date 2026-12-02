use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::Value;

fn bin_cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_sscasn-formasi"))
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/sample_formasi.json")
}

struct StubResponse {
    status_line: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl StubResponse {
    fn json(status_line: &str, body: impl Into<String>) -> Self {
        Self {
            status_line: status_line.to_string(),
            headers: vec![("Content-Type".to_string(), "application/json".to_string())],
            body: body.into(),
        }
    }

    fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }
}

struct StubServer {
    base_url: String,
    received_paths: Arc<Mutex<Vec<String>>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl StubServer {
    fn start(responses: Vec<StubResponse>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let addr = listener.local_addr().expect("local addr");
        let base_url = format!("http://{addr}");

        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let received_paths = Arc::new(Mutex::new(Vec::new()));
        let paths_clone = Arc::clone(&received_paths);

        let handle = thread::spawn(move || loop {
            let next_resp = {
                let mut guard = queue.lock().expect("lock queue");
                guard.pop_front()
            };
            let Some(resp) = next_resp else {
                break;
            };

            let (mut stream, _) = listener.accept().expect("accept stub connection");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("set read timeout");

            let mut req_buf = Vec::new();
            let mut chunk = [0u8; 1024];
            while !req_buf.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => req_buf.extend_from_slice(&chunk[..n]),
                    Err(_) => break,
                }
            }

            let req_text = String::from_utf8_lossy(&req_buf);
            if let Some(path) = req_text
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
            {
                paths_clone
                    .lock()
                    .expect("lock paths")
                    .push(path.to_string());
            }

            let mut wire = format!(
                "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                resp.status_line,
                resp.body.len()
            );
            for (name, value) in &resp.headers {
                wire.push_str(&format!("{name}: {value}\r\n"));
            }
            wire.push_str("\r\n");
            wire.push_str(&resp.body);

            stream
                .write_all(wire.as_bytes())
                .expect("write stub response");
            let _ = stream.flush();
        });

        Self {
            base_url,
            received_paths,
            handle: Some(handle),
        }
    }

    fn finish(mut self) -> Vec<String> {
        if let Some(handle) = self.handle.take() {
            handle.join().expect("stub server thread panicked");
        }
        self.received_paths.lock().expect("lock paths").clone()
    }
}

#[test]
fn fixture_pendidikan_search_includes_last_page_and_normalizes_query() {
    let output = bin_cmd()
        .args([
            "--pendidikan",
            "  s-1   TEKNIK  informatika ",
            "--fixture",
            fixture_path().to_str().expect("utf8 path"),
        ])
        .output()
        .expect("run binary");

    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());

    let records: Vec<Value> = serde_json::from_slice(&output.stdout).expect("valid JSON output");
    let ids: Vec<&str> = records
        .iter()
        .filter_map(|r| r["id_formasi"].as_str())
        .collect();

    assert_eq!(
        ids,
        vec![
            "FRM-2026-001",
            "FRM-2026-004",
            "FRM-2026-006",
            "FRM-2026-007"
        ]
    );
    assert_eq!(
        records[3]["pendidikan"][1].as_str(),
        Some("S-1   Teknik Informatika")
    );
}

#[test]
fn fixture_jabatan_search_keeps_same_jabatan_with_different_ids_and_matches_json_csv() {
    let json_out = bin_cmd()
        .args([
            "--jabatan",
            "  pranata   KOMPUTER ",
            "--fixture",
            fixture_path().to_str().expect("utf8 path"),
        ])
        .output()
        .expect("run json");

    assert_eq!(json_out.status.code(), Some(0));
    let json_records: Vec<Value> = serde_json::from_slice(&json_out.stdout).expect("valid json");
    assert_eq!(json_records.len(), 4);

    let json_ids: Vec<&str> = json_records
        .iter()
        .filter_map(|r| r["id_formasi"].as_str())
        .collect();
    assert_eq!(
        json_ids,
        vec![
            "FRM-2026-001",
            "FRM-2026-003",
            "FRM-2026-004",
            "FRM-2026-006"
        ]
    );

    let csv_out = bin_cmd()
        .args([
            "--jabatan",
            "Pranata Komputer",
            "--format",
            "csv",
            "--fixture",
            fixture_path().to_str().expect("utf8 path"),
        ])
        .output()
        .expect("run csv");

    assert_eq!(csv_out.status.code(), Some(0));
    assert!(csv_out.stderr.is_empty());

    let mut reader = csv::Reader::from_reader(csv_out.stdout.as_slice());
    let csv_rows: Vec<csv::StringRecord> = reader
        .records()
        .collect::<Result<Vec<_>, _>>()
        .expect("valid csv");
    assert_eq!(csv_rows.len(), json_records.len());

    let csv_ids: Vec<&str> = csv_rows.iter().map(|row| &row[5]).collect();
    assert_eq!(csv_ids, json_ids);
    assert_eq!(&csv_rows[3][3], "");
    assert_eq!(&csv_rows[3][4], "");
}

#[test]
fn fixture_empty_result_exits_zero_for_json_and_csv() {
    let json_out = bin_cmd()
        .args([
            "--jabatan",
            "Astronot Eksperimental",
            "--fixture",
            fixture_path().to_str().expect("utf8 path"),
        ])
        .output()
        .expect("run empty json");

    assert_eq!(json_out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&json_out.stdout).trim(), "[]");
    assert!(json_out.stderr.is_empty());

    let csv_out = bin_cmd()
        .args([
            "--pendidikan",
            "S-3 Astrofisika Terapan",
            "--format",
            "csv",
            "--fixture",
            fixture_path().to_str().expect("utf8 path"),
        ])
        .output()
        .expect("run empty csv");

    assert_eq!(csv_out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&csv_out.stdout),
        "jabatan,instansi,pendidikan,lokasi,kebutuhan,id_formasi,url_detail\n"
    );
    assert!(csv_out.stderr.is_empty());
}

#[test]
fn invalid_arguments_exit_with_code_2_and_empty_stdout() {
    let cases: &[&[&str]] = &[
        &[],
        &["--pendidikan", "S-1 TI", "--jabatan", "Pranata Komputer"],
        &["--pendidikan", "   "],
        &["--jabatan", ""],
    ];

    for args in cases {
        let out = bin_cmd().args(*args).output().expect("run cli");
        assert_eq!(out.status.code(), Some(2), "expected exit 2 for {args:?}");
        assert!(out.stdout.is_empty(), "stdout must be empty for {args:?}");
        assert!(
            !out.stderr.is_empty(),
            "stderr must be non-empty for {args:?}"
        );
    }
}

#[test]
fn default_live_mode_fails_clearly_with_exit_code_1_and_empty_stdout() {
    let out = bin_cmd()
        .args(["--jabatan", "Pranata Komputer"])
        .output()
        .expect("run live mode");

    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("SUMBER LIVE BELUM TERVERIFIKASI"));
    assert!(stderr.contains("HTTP 403"));
    assert!(stderr.contains("--fixture"));
}

#[test]
fn stub_http_handles_multipage_and_single_429_retry() {
    let page1 = r#"{
        "meta": {"page": 1, "has_more": true, "next_cursor": "cur-2", "total_records": 2},
        "data": [{
            "jabatan": "Pranata Komputer Ahli Pertama",
            "instansi": "BKN",
            "pendidikan": ["S-1 Teknik Informatika"],
            "lokasi": "Jakarta",
            "kebutuhan": 2,
            "id_formasi": "HTTP-1",
            "url_detail": "https://sscasn.bkn.go.id/daftar-formasi/"
        }]
    }"#;

    let page2 = r#"{
        "meta": {"page": 2, "has_more": false, "next_cursor": null, "total_records": 2},
        "data": [{
            "jabatan": "Pranata Komputer Ahli Pertama",
            "instansi": "Kemendagri",
            "pendidikan": ["S-1 Teknik Informatika"],
            "lokasi": "Bandung",
            "kebutuhan": 1,
            "id_formasi": "HTTP-2",
            "url_detail": null
        }]
    }"#;

    let server = StubServer::start(vec![
        StubResponse::json("429 Too Many Requests", r#"{"message":"rate limited"}"#)
            .with_header("Retry-After", "0"),
        StubResponse::json("200 OK", page1),
        StubResponse::json("200 OK", page2),
    ]);

    let out = bin_cmd()
        .args([
            "--jabatan",
            "Pranata Komputer",
            "--stub-url",
            &server.base_url,
            "--min-delay-ms",
            "0",
        ])
        .output()
        .expect("run stub multipage");

    let paths = server.finish();
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty());
    assert_eq!(paths, vec!["/formasi", "/formasi", "/formasi?cursor=cur-2"]);

    let records: Vec<Value> = serde_json::from_slice(&out.stdout).expect("valid json");
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["id_formasi"].as_str(), Some("HTTP-1"));
    assert_eq!(records[1]["id_formasi"].as_str(), Some("HTTP-2"));
}

#[test]
fn stub_http_second_page_403_emits_no_partial_stdout() {
    let page1 = r#"{
        "meta": {"page": 1, "has_more": true, "next_cursor": "cur-2", "total_records": 2},
        "data": [{
            "jabatan": "Pranata Komputer",
            "instansi": "BKN",
            "pendidikan": ["S-1 Teknik Informatika"],
            "lokasi": "Jakarta",
            "kebutuhan": 1,
            "id_formasi": "HTTP-1",
            "url_detail": null
        }]
    }"#;

    let server = StubServer::start(vec![
        StubResponse::json("200 OK", page1),
        StubResponse::json("403 Forbidden", r#"{"message":"bot access not allowed"}"#),
    ]);

    let out = bin_cmd()
        .args([
            "--jabatan",
            "Pranata Komputer",
            "--stub-url",
            &server.base_url,
            "--min-delay-ms",
            "0",
        ])
        .output()
        .expect("run stub 403 on page 2");

    let paths = server.finish();
    assert_eq!(paths, vec!["/formasi", "/formasi?cursor=cur-2"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        out.stdout.is_empty(),
        "stdout must stay empty when page 2 fails"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("AKSES DITOLAK"));
    assert!(stderr.contains("403"));
}

#[test]
fn stub_http_distinguishes_format_budget_rate_limit_and_network_errors() {
    // 1) Perubahan format respons (kebutuhan negatif)
    let bad_schema = r#"{
        "meta": {"page": 1, "has_more": false, "next_cursor": null},
        "data": [{
            "jabatan": "Pranata Komputer",
            "instansi": "BKN",
            "kebutuhan": -5
        }]
    }"#;
    let server1 = StubServer::start(vec![StubResponse::json("200 OK", bad_schema)]);
    let out1 = bin_cmd()
        .args([
            "--jabatan",
            "Pranata Komputer",
            "--stub-url",
            &server1.base_url,
            "--min-delay-ms",
            "0",
        ])
        .output()
        .expect("run bad schema");
    let _ = server1.finish();
    assert_eq!(out1.status.code(), Some(1));
    assert!(out1.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out1.stderr).contains("PERUBAHAN FORMAT RESPONS"));

    // 2) Batas request habis sebelum halaman terakhir
    let has_more_page = r#"{
        "meta": {"page": 1, "has_more": true, "next_cursor": "cur-2"},
        "data": [{
            "jabatan": "Pranata Komputer",
            "instansi": "BKN"
        }]
    }"#;
    let server2 = StubServer::start(vec![StubResponse::json("200 OK", has_more_page)]);
    let out2 = bin_cmd()
        .args([
            "--jabatan",
            "Pranata Komputer",
            "--stub-url",
            &server2.base_url,
            "--max-requests",
            "1",
            "--min-delay-ms",
            "0",
        ])
        .output()
        .expect("run budget exhausted");
    let _ = server2.finish();
    assert_eq!(out2.status.code(), Some(1));
    assert!(out2.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out2.stderr).contains("BATAS REQUEST TERCAPAI"));

    // 3) HTTP 429 dengan Retry-After > 30 detik tidak melakukan retry
    let server3 = StubServer::start(vec![StubResponse::json(
        "429 Too Many Requests",
        r#"{"message":"slow down"}"#,
    )
    .with_header("Retry-After", "45")]);
    let out3 = bin_cmd()
        .args([
            "--jabatan",
            "Pranata Komputer",
            "--stub-url",
            &server3.base_url,
            "--min-delay-ms",
            "0",
        ])
        .output()
        .expect("run 429 retry-after too large");
    let paths3 = server3.finish();
    assert_eq!(paths3.len(), 1);
    assert_eq!(out3.status.code(), Some(1));
    assert!(out3.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out3.stderr).contains("BATAS LAJU / HTTP 429"));

    // 4) Kegagalan jaringan (port tertutup)
    let unused_listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let closed_addr = unused_listener.local_addr().expect("local addr");
    drop(unused_listener);
    let closed_url = format!("http://{closed_addr}");

    let out4 = bin_cmd()
        .args([
            "--jabatan",
            "Pranata Komputer",
            "--stub-url",
            &closed_url,
            "--min-delay-ms",
            "0",
        ])
        .output()
        .expect("run network error");
    assert_eq!(out4.status.code(), Some(1));
    assert!(out4.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out4.stderr).contains("KEGAGALAN JARINGAN"));
}
