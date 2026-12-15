# rpost

API client berbasis terminal (TUI) untuk macOS/Linux, ditulis dengan Rust + ratatui.

`rpost` menyediakan request builder, response viewer, collection bergroup, riwayat request, dan session restore — tanpa meninggalkan terminal.

```text
┌Collections──────────┐ Request
│ ▾ Demo (2)          │ ┌Method──┐┌URL──────────────────────────┐
│   GET   Get users   │ │GET     ││https://api.example.com/users│
│   POST  Create user │ └────────┘└─────────────────────────────┘
│ ▾ Other (1)         │ Params | Headers | Body
│   GET   Health      │ ...
└─────────────────────┘ Response 200 · 42 ms · 128 B · JSON
```

## Fitur

- Request tab ganda; pindah, geser urutan, dan tutup semua tab lain.
- Method `GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, `OPTIONS`.
- URL, query params, headers, dan body raw/multipart.
- Auth UI Basic/Bearer/API key.
- Multipart form + file upload (`F6`).
- Format JSON body dengan `Ctrl+F`.
- Settings overlay `S`: timeout, batas riwayat, highlight JSON.
- JSON syntax highlighting pada response dan preview body.
- Respons: status, waktu, ukuran, body JSON/teks/binary, response headers, pencarian body, wrap, dan scroll.
- Collection bergroup: simpan, muat, rename, duplikasi, hapus, pindah group, rename/hapus group.
- Group kosong tetap tampil dan tersimpan.
- Pencarian collection di sidebar.
- Import dan export perintah `curl`, termasuk `-F`/`-T`.
- Riwayat 100 request terakhir dengan status, durasi, usia relatif, pencarian/filter, dan hapus entri.
- Session restore: tab, builder dirty, tab aktif, expanded group, filter, dan query sidebar.
- Copy URL/body/response via OSC52.
- Simpan raw response body ke file (`W`).
- Import Postman Collection v2.1 (`P`).
- Navigasi keyboard penuh + mouse, termasuk drag tab/baris sidebar dan drag collection ke group.
- Penanda tab dirty dan konfirmasi tutup/keluar.

## Kebutuhan

- macOS atau Linux (x86_64/ARM64)
- Terminal dengan dukungan warna 256 dan alternate screen
- OSC52 untuk fitur copy (beberapa terminal/tmux memerlukan konfigurasi)
- Untuk build dari source: Rust 1.88+, C toolchain, dan CMake (aws-lc untuk TLS)

## Instal via curl

Rilis `v0.1.3` menyediakan:

| Platform | Asset |
|---|---|
| Linux x86_64 (glibc 2.35+) | `rpost-v0.1.3-x86_64-unknown-linux-gnu.tar.gz` |
| Linux ARM64 (glibc 2.35+) | `rpost-v0.1.3-aarch64-unknown-linux-gnu.tar.gz` |
| macOS Intel + Apple Silicon | `rpost-v0.1.3-universal-apple-darwin.tar.gz` |

Instal versi rilis `v0.1.3`:

```sh
curl -fsSL https://raw.githubusercontent.com/afi3/rpost/v0.1.3/install.sh | sh
```

Atau installer dari `main` yang mengambil rilis terbaru:

```sh
curl -fsSL https://raw.githubusercontent.com/afi3/rpost/main/install.sh | sh
```

Installer:

- Mendeteksi OS/arsitektur.
- Mengunduh tarball + `checksums.txt` dari GitHub Releases.
- Memverifikasi SHA-256 sebelum memasang.
- Memasang ke `~/.local/bin/rp` dan mencetak petunjuk `PATH`.

Override:

```sh
curl -fsSL https://raw.githubusercontent.com/afi3/rpost/v0.1.3/install.sh \
  | RP_VERSION=0.1.3 RP_INSTALL_DIR="$HOME/bin" sh
```

Manual download: <https://github.com/afi3/rpost/releases/tag/v0.1.3>.

## Build dan jalankan

```sh
git clone https://github.com/afi3/rpost.git
cd rpost

cargo build --release
./target/release/rp
```

Untuk pengembangan:

```sh
cargo run
```

Hanya ada satu binary: `rp`.

CLI yang tersedia:

```sh
rp                 # TUI
rp --version       # versi (alias -V)
rp --help          # bantuan (alias -h)
rp --config PATH   # override path collections.json
```

`--config` hanya menerima bentuk dua argumen (`--config PATH`), bukan `--config=PATH`.

## Konfigurasi dan file data

Default (macOS/Linux):

```text
~/.config/rpost/collections.json
~/.config/rpost/session.json
~/.config/rpost/history.json
~/.config/rpost/settings.json
```

Urutan resolusi:

1. Argumen CLI `--config PATH`.
2. `RP_CONFIG` — path file collections.
3. `XDG_CONFIG_HOME` → `<XDG_CONFIG_HOME>/rpost/collections.json`.
4. `HOME` → `<HOME>/.config/rpost/collections.json`.
5. Fallback → `./collections.json`.

`session.json`, `history.json`, dan `settings.json` selalu berada di direktori yang sama dengan file collections.

`settings.json` menyimpan `timeout_secs`, `history_limit`, dan `highlight_json`. Semua dapat diubah lewat overlay `S`.

Timeout request dapat diatur:

```sh
RP_TIMEOUT_SECS=60 rp
```

Default 30 detik; nilai valid 1–3600 detik. `RP_TIMEOUT_SECS` mengoverride nilai settings saat startup. Settings overlay mengubah nilai runtime dan menyimpannya ke `settings.json`.

Contoh:

```sh
rp --config /tmp/rpost/collections.json
RP_CONFIG=/tmp/rpost/collections.json rp
```

Dengan `--config`, `session.json`, `history.json`, dan `settings.json` dibuat di direktori yang sama. Session ditulis saat aplikasi keluar normal (`q` atau `Ctrl+C`), bukan saat aplikasi masih berjalan.

Semua file ditulis atomik (`*.tmp` → `sync` → `rename`). File korup di-backup menjadi `*.corrupt-<epoch_ms>` dan aplikasi mulai dengan state kosong + banner error.

## Mulai cepat

1. Jalankan `rp`.
2. Tekan `Tab` sampai fokus URL, lalu `i` dan ketik URL.
3. `Ctrl+S` untuk mengirim.
4. `s` untuk menyimpan request ke collection.
5. `n` untuk tab baru, `Ctrl+Left/Right` untuk pindah tab.

## Keybindings

### Global

| Kunci | Aksi |
|---|---|
| `Tab` / `Shift+Tab` | Pindah fokus |
| `Ctrl+S` / `F5` | Kirim request |
| `s` | Simpan collection |
| `n` | Tab baru |
| `D` | Duplikasi tab |
| `x` / `Ctrl+W` | Tutup tab (konfirmasi jika dirty) |
| `X` | Tutup semua tab lain |
| `Ctrl+Left/Right` | Tab sebelumnya/berikutnya |
| `Ctrl+Shift+Left/Right` | Geser tab aktif |
| `I` | Import curl |
| `E` | Export curl |
| `H` | Riwayat request |
| `A` | Auth Basic/Bearer/API key |
| `S` | Settings |
| `W` | Simpan response body ke file |
| `P` | Import Postman Collection |
| `F6` | Toggle body Raw/Multipart |
| `y` | Copy sesuai fokus |
| `?` | Bantuan |
| `q` | Keluar |
| `Ctrl+C` | Keluar paksa |

### Sidebar

| Kunci | Aksi |
|---|---|
| `Up/Down`, `j/k` | Pindah baris |
| `Ctrl+U` / `Ctrl+D` | Pindah halaman (10 baris) |
| `Enter` / `Space` | Buka/lipat group; buka collection |
| `Left/Right`, `h/l` | Lipat/buka group |
| `/` | Cari collection |
| `Esc` | Hapus filter pencarian |
| `r` | Rename collection/group |
| `c` | Duplikasi collection |
| `o` | Urutkan collection dalam group |
| `O` | Urutkan semua group |
| `Shift+Up/Down` | Geser urutan collection atau group |
| `g` | Pindah collection ke group |
| `d` | Hapus collection/group kosong |
| `[` / `]` | Filter group |

### Request

| Kunci | Aksi |
|---|---|
| `m` | Ganti method |
| `i` / `Enter` | Edit URL, sel tabel, atau body |
| `Left/Right` | Pilih Params/Headers/Body |
| `a` / `d` / `Space` | Tambah/hapus/toggle baris |
| `Shift+Up/Down` | Geser urutan baris params/headers |
| `Ctrl+F` | Format JSON body (fokus/edit Body) |
| `F6` | Toggle body Raw/Multipart |
| `Esc` | Simpan buffer dan kembali |

### Response

| Kunci | Aksi |
|---|---|
| `j/k`, `PgUp/PgDn`, `g/G` | Scroll |
| `h/l` | Scroll horizontal |
| `w` | Toggle wrap |
| `v` | Body/Headers |
| `/` | Cari body |
| `n` / `N` | Hasil berikutnya/sebelumnya |
| `y` | Copy response/headers |
| `Esc` | Hapus pencarian |

### Riwayat (`H`)

| Kunci | Aksi |
|---|---|
| `j/k`, `PgUp/PgDn`, `g/G` | Pilih entri |
| `/` | Cari URL/method/status/error |
| `Enter` | Buka entri ke tab baru |
| `d` | Hapus entri |
| `D` + `y` | Hapus semua riwayat |
| `Esc` / `H` | Tutup |

### Auth (`A`)

| Kunci | Aksi |
|---|---|
| `Tab`/`Up`/`Down` | Pindah field |
| `Left`/`Right` | Ganti kind/lokasi |
| `Enter` | Simpan ke header/param |
| `Esc` | Batal |

Basic mengisi `Authorization: Basic`, Bearer mengisi `Authorization: Bearer`; API key mengisi header atau query param.

### Settings (`S`)

| Kunci | Aksi |
|---|---|
| `Tab`/`Up`/`Down` | Pindah field |
| `Space`/`Left`/`Right` | Toggle highlight |
| `Enter` | Simpan ke `settings.json` |
| `Esc` | Batal |

## Multipart dan file

Tekan `F6` di Body untuk beralih `Raw` ↔ `Multipart`. Format body multipart satu part per baris:

```text
name=Ada
file=@/tmp/avatar.png
# komentar
```

- `name=value` → text part.
- `name=@/path` → file part; file dibaca saat request dikirim.
- Baris kosong dan `#` diabaikan.
- Boundary/Content-Type dibuat otomatis.
- Error format/file/tidak ada part memblokir request.

## Import dan export curl

### Import

1. Tekan `I`.
2. Paste perintah curl.
3. `Ctrl+S`, `F5`, atau `Ctrl+Enter`.

Contoh:

```sh
curl -X POST "https://httpbin.org/post" \
  -H "Content-Type: application/json" \
  -H "Accept: application/json" \
  -H "Authorization: Bearer my-token" \
  -d '{"userId":42,"active":true}'
```

Yang didukung antara lain:

- `-X/--request`, `-H/--header`
- `-d/--data`, `--data-raw`, `--data-binary`, `--data-urlencode`, `--json`
- `-G/--get`
- `-u/--user` (Basic auth)
- `-A/--user-agent`, `-e/--referer`, `-b/--cookie` (`name=value`)
- `-I/--head`
- `-F/--form`, `-T/--upload-file`
- Kutip, escape, dan line continuation

`-K` dan referensi `-d @file` ditolak.

### Export

Tekan `E` untuk preview `curl` dari request aktif. `Enter`, `c`, atau `y` menyalin command via OSC52. Tidak ada file yang ditulis.

Body hanya diekspor untuk `POST`/`PUT`/`PATCH`; header `Content-Type: application/json` ditambahkan bila belum ada. Multipart diekspor sebagai `-F` per part.

## Import Postman

Tekan `P`, isi path file JSON Postman Collection v2.1, lalu `Enter`.

- Folder menjadi group; nested folder menjadi `Parent / Child`.
- Request top-level masuk `General`.
- Method, URL/query, headers, body raw/formdata/urlencoded, dan auth Basic/Bearer/API key dipetakan.
- Formdata menjadi body Multipart.
- Nama bentrok diberi suffix ` (import)`.
- Request tanpa URL/method tidak dikenal dilewati.

Export Postman/OpenAPI belum didukung.

## Simpan response

Tekan `W` saat tab punya response. Isi path, lalu `Enter`.

- JSON → default `.json`; teks → `.txt`; binary → `.bin`.
- Yang ditulis adalah body mentah, bukan tampilan pretty-print.
- Response truncated disimpan sebesar data yang diterima dan ditandai `(dipotong)`.
- `Esc` membatalkan.

## Session dan riwayat

- Session disimpan saat keluar normal atau `Ctrl+C`.
- Yang dipulihkan: tab, method, URL, params, headers, body, body mode, group, nama collection, draft title, section, dirty flag, tab aktif, expanded group, filter group, dan query sidebar.
- Response/loading tidak dipulihkan.
- Riwayat mencatat request saat dikirim, lalu mengisi status/durasi/error saat response/abort.
- Riwayat dibatasi 100 entri terbaru.

## Copy dan clipboard

`y` pada URL/body/response/headers menyalin via OSC52. Beberapa terminal membutuhkan izin clipboard. Di tmux, pastikan `set-clipboard` sesuai dengan terminal.

## Pengembangan

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build
```

CI menjalankan perintah yang sama.

Struktur utama:

```text
src/main.rs      entry point, event loop, terminal lifecycle
src/app.rs       state, keybindings, overlays, persistence orchestration
src/ui.rs        rendering ratatui
src/http.rs      eksekusi request dan pemrosesan response
src/model.rs     tipe bersama
src/storage.rs   collections, session, history
src/curl.rs      import/export curl
```

Spesifikasi lengkap ada di [`MASTER.md`](MASTER.md).

## Batasan

Bukan tujuan proyek ini:

- OAuth2, cookie jar, dan penyimpanan auth terpisah dari header/param.
- Proxy, environment variables, interpolasi variabel.
- Export Postman/OpenAPI dan folder bertingkat sebagai UI tersendiri.
- GraphQL, WebSocket, SSE, HTTP/3, custom CA, toggle verifikasi TLS.
- Plugin system dan halaman settings lanjutan selain overlay `S`.

## Lisensi

MIT. Lihat [`LICENSE`](LICENSE).
