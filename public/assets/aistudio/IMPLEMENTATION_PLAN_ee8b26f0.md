# Rencana implementasi — SSCASN Formasi CLI

Implementasi Rust dibagi menjadi empat tahap. Jalur pengambilan data dipilih setelah kontrak sumber terverifikasi. Persyaratan produk ada di [PRD](PRD.md).

## 1. Verifikasi sumber data

- Periksa alur pencarian publik SSCASN untuk satu nama pendidikan dan satu jabatan. Catat filter wajib, apakah pilihan pendidikan memerlukan referensi atau jenjang, kolom hasil, mekanisme pagination, tanda hasil kosong, dan identitas record. [Daftar Formasi SSCASN](https://sscasn.bkn.go.id/daftar-formasi/)
- Identifikasi sumber data yang digunakan halaman atau disediakan secara resmi. Catat host, path, kebijakan akses otomatis, metode baca, parameter, dan bentuk respons. Periksa aturan untuk URL data yang sebenarnya. Izin untuk halaman daftar berlaku spesifik pada path halaman. [robots.txt SSCASN](https://sscasn.bkn.go.id/robots.txt)
- Pilih jalur HTTP langsung bila sumber publik mengizinkannya. Gunakan filter server jika terbukti mengembalikan semua kandidat yang diperlukan. Jika nama dipetakan ke ID referensi, resolusi harus mencakup semua referensi yang cocok. Jika filter server terlalu sempit, gunakan pencocokan lokal hanya pada dataset publik yang cakupannya bisa dibuktikan dan muat dalam batas permintaan.
- Bila akses otomatis atau cakupan salah satu filter belum dapat dipastikan, cari sumber publik resmi yang mengizinkan akses dan punya data setara. Jika tidak tersedia, lanjutkan pengujian CLI dengan fixture dan tunda rilis MVP.

**Verifikasi tahap ini** — simpan contoh respons yang relevan atau fixture sintetis dengan bentuk yang sama, aturan akses, serta bukti cara membedakan halaman terakhir, hasil kosong, dan kegagalan. HTML awal telah diperiksa dan masih berupa pesan pemuatan.

## 2. Bangun CLI dan pengambilan data

- Buat crate biner `sscasn-formasi` dengan `clap` untuk argumen, `reqwest::blocking` untuk HTTP, serta `serde` dan `serde_json` untuk model dan JSON. Simpan parsing argumen dan ekspor di `src/main.rs`, serta request, decoding, dan pagination di `src/sscasn.rs`. Pilih decoder sesuai format yang ditemukan pada tahap 1.
- Terapkan satu filter wajib, validasi setelah normalisasi, dan pencocokan pada field yang sesuai. Pertahankan ejaan sumber saat menulis hasil. Jika sumber memakai ID, pertahankan pemetaan nama ke ID di sisi integrasi SSCASN.
- Ambil halaman secara berurutan. Nilai awal yang diusulkan adalah jeda minimal 1 detik antarpanggilan, timeout 15 detik per panggilan, dan maksimal 30 request per proses. Hitung juga lookup dan retry. Sesuaikan nilai terhadap aturan sumber. Untuk HTTP 429, lakukan paling banyak satu retry setelah menunggu `Retry-After` yang valid, jika waktu tunggu maksimal 30 detik dan anggaran request masih tersisa. HTTP 401/403 menghentikan proses.
- Gunakan penanda halaman terakhir dari sumber yang telah diuji. Anggap cursor yang berulang, respons yang melanggar skema, atau anggaran habis sebelum halaman terakhir sebagai kegagalan. Cegah duplikat antarpagina hanya bila sumber menyediakan ID atau kunci unik yang terverifikasi.

**Verifikasi tahap ini** — uji argumen, pencocokan, dan alur beberapa halaman dengan fixture atau server stub lokal. Pastikan formasi dengan jabatan sama tetap terpisah jika ID berbeda.

## 3. Ekspor dan kontrak proses

- Tampung hasil sampai pencarian selesai. Tulis JSON array atau CSV melalui crate `csv` dengan urutan kolom tetap. Terapkan escaping CSV dan amankan sel teks yang dapat dibaca spreadsheet sebagai formula. Pertahankan teks asli dalam JSON.
- Gunakan exit code `0` untuk sukses, termasuk kosong, `2` untuk argumen salah, dan `1` untuk kegagalan sumber atau penulisan output. Cetak alasan yang bisa ditindaklanjuti ke stderr. Bedakan penolakan akses, batas request, perubahan format, dan kegagalan jaringan dalam pesannya.
- Tambahkan contoh pemasangan lokal dan pemakaian kedua filter di README implementasi.

**Verifikasi tahap ini** — uji CSV dengan koma, kutip, baris baru, dan awalan formula. Uji hasil kosong dan kegagalan halaman kedua. Untuk kegagalan sumber, pastikan stdout kosong dan status nonzero.

## 4. Validasi rilis

- Jalankan `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, dan `cargo test`. Pengujian rutin berjalan tanpa menghubungi SSCASN.
- Di luar pengujian rutin, jalankan smoke test terbatas untuk kedua filter lewat jalur yang diizinkan. Bandingkan beberapa record dan kelengkapan halaman dengan tampilan resmi. Catat tanggal, filter, jumlah request, dan hasil per mode. Gunakan fixture berhalaman banyak bila portal sedang minim data.
- Rilis setelah kriteria PRD terpenuhi dan kedua mode lolos verifikasi integrasi. Jika data portal belum memungkinkan verifikasi, dokumentasikan bagian yang tertunda.
