# PRD — SSCASN Formasi CLI

## Tujuan

Calon pelamar dapat mencari formasi publik SSCASN dari terminal berdasarkan nama kualifikasi pendidikan atau nama jabatan. Hasil bisa diolah di terminal atau dibuka di spreadsheet. CLI mengambil data saat dijalankan dan menggunakan portal SSCASN sebagai sumber. [Daftar Formasi SSCASN](https://sscasn.bkn.go.id/daftar-formasi/)

## Temuan sumber

Pada 2 Desember 2026, halaman daftar mengembalikan HTTP 200. Metadata halaman menyebut pencarian berdasarkan instansi, jabatan, dan kualifikasi pendidikan. HTML awal berisi pesan `Memuat Data...` dan merujuk ke komponen JavaScript untuk daftar formasi. Perilaku filter, struktur respons data, dan pagination masih perlu diverifikasi. [Daftar Formasi SSCASN](https://sscasn.bkn.go.id/daftar-formasi/)

`robots.txt` mengizinkan path halaman daftar secara spesifik dan memblokir path lain secara default dengan beberapa pengecualian. Setiap URL data yang akan diakses CLI perlu diperiksa sesuai host dan path-nya. [robots.txt SSCASN](https://sscasn.bkn.go.id/robots.txt)

## Perilaku MVP

| Kebutuhan | Perilaku |
| --- | --- |
| Cari pendidikan | `--pendidikan "S-1 Teknik Informatika"` mencocokkan nama kualifikasi pendidikan yang dipublikasikan untuk formasi. |
| Cari jabatan | `--jabatan "Pranata Komputer"` mencocokkan nama jabatan yang dipublikasikan. |
| Aturan pencarian | Tepat satu filter wajib diisi. Pencocokan substring mengabaikan kapitalisasi dan spasi berlebih. Jenjang, tanda baca, serta istilah mengikuti data sumber. |
| Cakupan | Ambil semua halaman yang diperlukan untuk satu pencarian, dalam batas permintaan per proses. CLI melaporkan kegagalan bila batas tercapai sebelum hasil lengkap. |
| Ekspor | JSON sebagai default, CSV dengan `--format csv`. Satu record per formasi sumber. Data ke stdout, pesan kesalahan ke stderr. |
| Hasil kosong | Sukses dengan array JSON kosong atau CSV yang hanya berisi header, setelah sumber mengonfirmasi hasil kosong. |
| Gangguan sumber | Timeout, akses ditolak, format sumber berubah, atau pagination gagal menghasilkan exit code nonzero tanpa menerbitkan hasil pencarian parsial. |

Contoh antarmuka yang direncanakan

```sh
sscasn-formasi --pendidikan "S-1 Teknik Informatika"
sscasn-formasi --jabatan "Pranata Komputer" --format csv > formasi-pranata-komputer.csv
```

## Kontrak keluaran

| Kolom | Isi |
| --- | --- |
| `jabatan`, `instansi` | Nama sesuai sumber. Keduanya wajib pada setiap record. |
| `pendidikan` | Daftar kualifikasi yang tersedia. JSON memakai array string atau `null`. CSV memakai array JSON dalam satu sel, atau sel kosong jika data tidak tersedia. |
| `lokasi`, `kebutuhan` | Lokasi penempatan dan jumlah kebutuhan jika tersedia. Jumlah kebutuhan berupa bilangan bulat nonnegatif. |
| `id_formasi`, `url_detail` | ID asli dan tautan detail resmi jika sumber menyediakannya. |

Field opsional yang absen menjadi `null` di JSON dan sel kosong di CSV. Formasi dengan jabatan sama di instansi atau penempatan berbeda tetap menjadi record terpisah. Pencarian pendidikan harus didukung oleh data kualifikasi yang bisa diperiksa atau oleh filter sumber yang semantiknya terverifikasi.

## Kriteria penerimaan

- Kedua mode pencarian lulus uji dengan data lebih dari satu halaman. Rekaman yang cocok pada halaman terakhir ikut keluar.
- Hasil untuk kapitalisasi campuran dan spasi berlebih konsisten. Input kosong, kedua filter sekaligus, dan tanpa filter ditolak sebelum akses jaringan.
- Formasi berbeda dengan nama jabatan yang sama tetap muncul. CSV dan JSON memuat himpunan record yang sama.
- Hasil kosong berstatus sukses. Penolakan akses, perubahan format respons, dan pencarian yang terhenti di tengah berstatus gagal dengan pesan berbeda di stderr.
- Sebelum rilis, jalankan satu pencarian terarah per mode pada jalur sumber yang diizinkan dan bandingkan sampelnya dengan daftar resmi. Simpan bukti pemeriksaan dan tanggalnya. Jika sumber belum dapat diverifikasi, status integrasi tetap tertunda.

## Di luar lingkup MVP

Login, pendaftaran, data pribadi, pencarian tanpa filter, kombinasi filter, arsip lintas tahun, sinkronisasi terjadwal, dan notifikasi.
