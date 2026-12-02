# sscasn-formasi

CLI Rust untuk mencari formasi publik SSCASN berdasarkan nama **kualifikasi pendidikan** (`--pendidikan`) atau nama **jabatan** (`--jabatan`), dengan keluaran **JSON** (default) maupun **CSV** (`--format csv`).

## Status Integrasi Live

Berdasarkan verifikasi sumber data publik pada **2 Desember 2026** (rincian di [`docs/source_verification.md`](docs/source_verification.md)):

- Halaman `https://sscasn.bkn.go.id/daftar-formasi/` mengembalikan `HTTP 200`, tetapi datanya dimuat melalui backend `https://api-rekrutmen.bkn.go.id`.
- Akses HTTP otomatis ke `https://api-rekrutmen.bkn.go.id` ditolak eksplisit dengan **`HTTP 403 Forbidden`** (`{"message":"bot access not allowed","status":"error"}`).
- `robots.txt` pada `sscasn.bkn.go.id` hanya mengizinkan path halaman tertentu, dan belum tersedia API/dataset publik resmi pengganti yang setara.

Karena itu:
- **Mode live (default)** mengembalikan exit code `1` dengan pesan error yang jelas di `stderr` dan `stdout` kosong (tidak menebak endpoint/parameter).
- **Mode offline (`--fixture <PATH>`)** dan **server stub HTTP lokal (`--stub-url <URL>`)** siap dipakai untuk build, eksekusi, dan pengujian penuh.

## Prasyarat & Build

Pastikan toolchain Rust (`rustc` dan `cargo`) sudah terpasang.

```sh
# Build debug
cargo build

# Build release
cargo build --release

# Pasang binary secara lokal
cargo install --path .
```

## Contoh Penggunaan Kedua Filter

### Filter `--pendidikan` (JSON default, offline fixture)

```sh
cargo run -- --pendidikan "S-1 Teknik Informatika" --fixture fixtures/sample_formasi.json
```

### Filter `--jabatan` dengan ekspor CSV (offline fixture)

```sh
cargo run -- --jabatan "Pranata Komputer" --format csv --fixture fixtures/sample_formasi.json > formasi-pranata-komputer.csv
```

### Mode live default (akan gagal jelas sebelum sumber resmi terverifikasi)

```sh
cargo run -- --jabatan "Pranata Komputer"
```

## Kontrak Keluaran & Kode Keluar

- Kolom tetap: `jabatan`, `instansi`, `pendidikan`, `lokasi`, `kebutuhan`, `id_formasi`, `url_detail`.
- Field opsional absen menjadi `null` di JSON dan sel kosong di CSV.
- CSV menggunakan crate `csv` (escaping RFC 4180) dan memberi awalan `'` pada sel teks berawalan formula spreadsheet (`=`, `+`, `-`, `@`, `\t`, `\r`); JSON mempertahankan teks asli sumber.
- Exit code:
  - `0`: sukses (termasuk hasil kosong: `[]` untuk JSON atau header saja untuk CSV).
  - `1`: kegagalan sumber (mode live belum terverifikasi, akses ditolak, batas request, perubahan format, pagination, jaringan) atau gagal menulis output, dengan `stdout` kosong.
  - `2`: argumen tidak valid (tanpa filter, kedua filter sekaligus, nilai kosong/spasi, atau parameter invalid).

## Pengujian Lokal

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
