# Verifikasi Sumber Data Publik — SSCASN Formasi CLI

Tanggal pemeriksaan: **2 Desember 2026 (UTC)**

## 1. Pemeriksaan Halaman Daftar Formasi (`https://sscasn.bkn.go.id/daftar-formasi/`)

- **Status HTTP**: `200 OK` (`server: nginx/1.27.5`, dibangkitkan dengan Astro).
- **HTML awal**: Hanya memuat placeholder `Memuat Data...` dan komponen client-side `/_astro/DaftarFormasi.CxDYbc7_.js`.
- **Content-Security-Policy (`connect-src`)**: Menunjuk ke `https://api-rekrutmen.bkn.go.id` dan `https://dev-api-rekrutmen.bkn.go.id`.
- **Pengamatan browser headless pada `/daftar-formasi/`**:
  - Tab seleksi yang tampil: `Seleksi CASN Nasional 2026`, `Seleksi CASN Guru Agama Sekolah Rakyat 2026`, `Seleksi CASN Sekolah Rakyat 2026`.
  - Input filter yang teramati pada tampilan awal: `Nama Jabatan`, `Lokasi Formasi`, `Jenis Formasi` (filter `Kualifikasi Pendidikan` belum terverifikasi pada halaman yang dimuat).
  - Request XHR/Fetch yang dipicu halaman:
    - `GET https://api-rekrutmen.bkn.go.id/portal/api/event`
    - `GET https://api-rekrutmen.bkn.go.id/portal/api/spf/01a1f6d0-b9de-7098-8ffc-ea929f5ad285`

## 2. Kebijakan Akses Otomatis (`robots.txt` & API Gateway)

- **`https://sscasn.bkn.go.id/robots.txt`** (`HTTP 200 OK`):
  ```text
  User-agent: *
  Disallow: /
  Allow: /$
  Allow: /daftar-formasi$
  Allow: /daftar-formasi/$
  Allow: /faq$
  Allow: /faq/$
  Allow: /dasar-hukum$
  Allow: /dasar-hukum/$
  Allow: /buku-petunjuk$
  Allow: /buku-petunjuk/$
  Allow: /favicon32.png
  Allow: /favicon.ico
  Allow: /assets/
  Sitemap: https://sscasn.bkn.go.id/sitemap-index.xml
  ```
  Izin hanya berlaku pada path halaman tertentu, bukan pada endpoint API.
- **`https://api-rekrutmen.bkn.go.id/robots.txt`**:
  Mengembalikan respons Kong Gateway: `{"message":"no Route matched with those values"}`.
- **Akses HTTP langsung (`curl`) ke `https://api-rekrutmen.bkn.go.id/portal/api/event` dan `/portal/api/spf/01a1f6d0-b9de-7098-8ffc-ea929f5ad285`**:
  Mengembalikan **`HTTP/1.1 403 Forbidden`** (`server: kong/3.9.3`) dengan body:
  ```json
  {"message":"bot access not allowed","status":"error"}
  ```
- **Alternatif dataset resmi publik**:
  Pencarian pada `data.go.id` dan `bkn.go.id` hanya menemukan data statistik agregat ASN, bukan dataset formasi aktif per jabatan/kualifikasi pendidikan yang setara dengan portal SSCASN.

## 3. Keputusan Tahap 1

Sesuai `IMPLEMENTATION_PLAN.md` Tahap 1:
1. Akses HTTP otomatis ke backend `api-rekrutmen.bkn.go.id` ditolak secara eksplisit oleh server (`HTTP 403: bot access not allowed`), dan kontrak pagination maupun filter kualifikasi pendidikan belum dapat diverifikasi pada jalur yang diizinkan.
2. CLI **tidak** menebak endpoint/parameter dan **tidak** melakukan bypass proteksi bot.
3. Mode live default mengembalikan exit code `1` dengan pesan error yang jelas di `stderr` tanpa output parsial di `stdout`.
4. Seluruh alur CLI, filter, pagination, retry 429, abort 401/403, deduplikasi ID, serta ekspor JSON/CSV diimplementasikan lengkap dan diuji offline memakai `fixtures/sample_formasi.json` serta server stub HTTP lokal (`--stub-url`).
5. Rilis MVP live ditunda sampai tersedia jalur akses publik resmi yang diizinkan dan terverifikasi untuk kedua mode pencarian.

## 4. Kontrak Fixture Sintetis & Server Stub Lokal

Cara membedakan kondisi pada envelope halaman (`PageResponse`):
- **Halaman terakhir**: `meta.has_more == false` dan `meta.next_cursor == null`.
- **Hasil kosong**: HTTP 200 dengan `meta.has_more == false`, `meta.next_cursor == null`, dan `data` kosong (atau tidak ada record cocok hingga halaman terakhir).
- **Kegagalan**: Status HTTP non-2xx (`401`/`403` berhenti langsung, `429` maksimal 1 retry jika `Retry-After` valid `<= 30` detik dan anggaran cukup), JSON/skema tidak sesuai, `jabatan`/`instansi` kosong, `kebutuhan` negatif, cursor berulang, atau anggaran request habis sebelum `has_more == false`.
