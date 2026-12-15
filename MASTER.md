# rpost — TUI API Client (Spesifikasi v3)

Dokumen ini adalah **sumber kebenaran tunggal**. Jika implementasi bertentangan dengan dokumen ini, implementasi yang salah.

- Package Rust: `rpost`
- Binary: `rp` (hanya satu)
- Target: API client seperti Postman di terminal
- Platform: macOS/Linux (Windows tidak diuji)

---

## 1. Ruang Lingkup & Non-Goals

### 1.1 Yang termasuk

- Beberapa request tab terbuka sekaligus; tiap tab punya builder, response, dan status loading sendiri; urutan tab bisa diubah dan tab lain bisa ditutup sekaligus.
- Koleksi tersimpan dalam **group**; sidebar berbentuk pohon group → collection, bisa difilter per group dan dicari.
- Method: `GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, `OPTIONS`.
- Request builder: URL, query params, headers, raw JSON body, dan multipart body dengan file upload; urutan baris params/headers bisa digeser; format JSON body dengan `Ctrl+F`.
- Response viewer: status, waktu, ukuran, body JSON/teks/binary, header response, pencarian body, dan JSON syntax highlighting.
- Koleksi: simpan, muat, timpa, hapus, rename, duplikasi, geser urutan, urutkan alfabetis, pilih group, pindah group langsung dari sidebar, serta rename/hapus group.
- Group kosong tetap ditampilkan dan disimpan; urutan group dapat diubah dan diurutkan alfabetis.
- Auth UI Basic/Bearer/API key (menulis header/parameter request).
- Import Postman Collection v2.1 (JSON) ke collection + group.
- Import perintah `curl` satu baris ke tab baru, termasuk `-F`/`-T`.
- Navigasi keyboard penuh, ditambah klik, scroll, drag tab, dan drag baris sidebar dengan mouse.
- Export request aktif menjadi perintah curl dan menyalinnya ke clipboard terminal via OSC52.
- Penanda tab dirty, konfirmasi tutup/keluar, dan duplikasi tab.
- Distribusi rilis `v0.1.3` dengan installer `curl` untuk Linux x86_64/ARM64 dan macOS universal.
- Session restore: tab, builder yang belum disimpan, tab aktif, expanded group, filter group, dan query sidebar dipulihkan saat start.
- Riwayat request: 100 entri terakhir, overlay `H`, buka entri ke tab baru, dan hapus entri.
- Copy URL/body/response via OSC52, simpan raw response body ke file, dan overlay bantuan `?`.
- Settings overlay `S`: timeout, batas riwayat, dan toggle JSON highlighting; disimpan di `settings.json`.

### 1.2 Non-goals (jangan diimplementasikan)

- OAuth2, cookie jar, dan penyimpanan auth terpisah dari header/parameter.
- Proxy, environment variables, variable interpolation.
- Export Postman/OpenAPI dan folder bertingkat sebagai UI tersendiri.
- GraphQL, WebSocket, SSE, HTTP/3, custom CA, toggle verifikasi TLS.
- Plugin system dan pengaturan UI lanjutan selain settings overlay.

---

## 2. Tech Stack & `Cargo.toml`

Versi di bawah adalah versi crates.io per 2026-12-06 dan sudah dicek saling kompatibel. Jangan menaikkan salah satu tanpa mengecek pasangan `ratatui` / `crossterm` / `ratatui-textarea` / `tui-input`. `Cargo.lock` wajib di-commit.

```toml
[package]
name = "rpost"
version = "0.1.4"
edition = "2024"
rust-version = "1.88"

[[bin]]
name = "rp"
path = "src/main.rs"

[dependencies]
ratatui = "0.30.2"
crossterm = { version = "0.29.0", features = ["event-stream"] }
ratatui-textarea = "0.9.5"
tui-input = "0.15.5"
tokio = { version = "1.54.1", features = ["rt-multi-thread", "macros", "sync", "time"] }
reqwest = { version = "0.13.5", default-features = false, features = ["rustls", "http2", "json", "gzip", "multipart"] }
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"
anyhow = "1.0"
futures = "0.3"
```

Alasan keputusan:

| Pilihan | Alasan |
|---|---|
| `[[bin]] name = "rp"` saja | Satu artefak; `package.name` sudah `rpost` |
| `tokio` tanpa `full` | Hanya butuh runtime, macro, channel, timer |
| `crossterm` fitur `event-stream`, `osc52` | `EventStream` untuk `tokio::select!`; copy export via OSC52 |
| `ratatui-textarea` | Editor multiline untuk Body; 0.9.x kompatibel dengan ratatui 0.30 |
| `tui-input` | Line editor untuk URL, sel tabel, nama/group, import curl |
| `reqwest` `rustls` | TLS portabel tanpa OpenSSL runtime; binary Linux tidak bergantung `libssl` |
| `reqwest` `multipart` | Multipart form + file upload |
| `reqwest` tanpa `system-proxy` | Proxy adalah non-goal; perilaku deterministik |
| `serde` fitur `derive` | Schema storage |

---

## 3. Struktur File

| File | Tanggung jawab |
|---|---|
| `src/main.rs` | `#[tokio::main]`, terminal guard, event loop, wiring channel |
| `src/model.rs` | Tipe bersama: `Method`, `Row`, `Collection`, `ResponseData`, `Focus`, `PaneMode`, `RequestSection`, `SaveField` |
| `src/app.rs` | `App`, `RequestPane`, state per tab, transisi mode, handler key/event, simpan/hapus/import |
| `src/ui.rs` | Semua rendering ratatui; tidak mengubah state bisnis |
| `src/http.rs` | Build request, eksekusi async, pemrosesan response |
| `src/storage.rs` | Resolusi path, load/save atomik, recovery file korup |
| `src/curl.rs` | Parser perintah curl menjadi request; generator curl dari request |

CI: `.github/workflows/ci.yml` menjalankan fmt, clippy, test, dan build di Ubuntu.

Aturan dependensi: `model` tidak mengimpor modul lain; `app` boleh mengimpor `model`/`http`/`storage`/`curl`; `ui` menerima `&mut App` hanya untuk widget state (`ListState`, `TableState`, `TextArea`, `Input`) dan tidak mengubah data request/koleksi; `http`, `storage`, dan `curl` tidak mengimpor `ui`/`app`.

---

## 4. Model Data

### 4.1 Tipe inti

```rust
enum Method { Get, Post, Put, Patch, Delete, Head, Options }
enum Focus { Sidebar, Method, Url, Sections, RequestContent, Response }
enum RequestSection { Params, Headers, Body }
enum BodyMode { Raw, Multipart }
enum PaneMode { Normal, Editing(EditTarget), Loading }
enum EditTarget { Url, ParamCell { row: usize, col: Col }, HeaderCell { row: usize, col: Col }, Body }
enum Col { Key, Value }
enum SaveField { Name, Group }
enum ConfirmKind { DeleteCollection(usize), OverwriteCollection(String) }

struct Row { key: String, value: String, enabled: bool }
struct Collection {
    name: String,
    group: String,       // default "General"
    method: Method,
    url: String,
    params: Vec<Row>,
    headers: Vec<Row>,
    body: String,
    body_mode: BodyMode,
    updated_at: u64,     // epoch milliseconds
}
struct ResponseData {
    status: Option<u16>,
    duration_ms: u128,
    size_bytes: usize,
    truncated: bool,
    rendered: String,
    is_json: bool,
    is_binary: bool,
    headers: Vec<(String, String)>,
    error: Option<String>,
}
enum ResponseView { Body, Headers }
struct ResponseSearch { query: String, matches: Vec<usize>, current: usize }
```

### 4.2 RequestPane (satu tab request)

```rust
struct RequestPane {
    id: u64,                    // identitas stabil untuk hasil HTTP
    method: Method,
    url: Input,
    params: Vec<Row>,
    headers: Vec<Row>,
    body: TextArea<'static>,
    body_mode: BodyMode,
    section: RequestSection,
    mode: PaneMode,
    response: Option<ResponseData>,
    current_name: Option<String>,
    draft_title: Option<String>, // mis. "Imported"; dipakai jika current_name None
    group: String,
    param_state: TableState,
    header_state: TableState,
    param_col: Col,
    header_col: Col,
    cell_editor: Input,
    response_scroll: u16,
    response_hscroll: u16,
    response_wrap: bool,
    response_view_height: u16,
    body_scroll: u16,
    body_view_height: u16,
    response_view: ResponseView,
    search: Option<ResponseSearch>,
    search_input: Option<Input>,
    dirty: bool,
}
```

`ConfirmKind` mencakup hapus collection, timpa collection, hapus group, tutup pane, dan keluar. `RenameGroupDialog` menyimpan nama lama + input nama baru.

### 4.3 State `App`

```rust
struct App {
    focus: Focus,
    tabs: Vec<RequestPane>,     // minimal satu; tidak pernah kosong
    active_tab: usize,
    collections: Vec<Collection>,
    groups: Vec<String>,          // group eksplisit, termasuk yang kosong
    expanded_groups: BTreeSet<String>,
    group_filter: Option<String>, // None = All
    history: Vec<HistoryEntry>,   // maks 100, urut lama -> baru
    history_open: bool,
    history_state: ListState,
    rename_collection: Option<RenameCollectionDialog>,
    sidebar_state: ListState,
    status: Option<StatusMessage>,
    spinner_tick: usize,
    quit: bool,
    save_dialog: Option<SaveDialog>,
    confirm: Option<ConfirmKind>,
    import_dialog: Option<ImportDialog>,
    hit: HitAreas,              // area klik dari frame terakhir
}
struct SaveDialog { name: Input, group: Input, field: SaveField }
struct ImportDialog { input: Input }
enum SidebarRow { Group(String), Collection(usize) }
```

Sidebar adalah pohon: setiap group adalah parent row yang bisa dilipat, collection adalah child row. `groups` menyimpan group eksplisit agar group kosong tetap ada. `expanded_groups` menyimpan state buka/lipat (default semua terbuka).

Aturan: `current_name` hanya berubah saat memuat koleksi atau menyimpan berhasil. Mengedit builder tidak mengubah `current_name`.

### 4.4 Konstanta

| Konstanta | Nilai |
|---|---|
| `DEFAULT_TIMEOUT` | 30 detik (bisa dioverride `RP_TIMEOUT_SECS`, 1–3600) |
| `MAX_RESPONSE_BYTES` | 10 MiB |
| `MAX_PRETTY_BYTES` | 1 MiB |
| `MAX_BINARY_PREVIEW` | 4 KiB |
| `SPINNER_INTERVAL` | 100 ms |
| `SIDEBAR_WIDTH` | 28 kolom |
| `MIN_TERMINAL` | 60 × 24 |
| `MAX_SAVE_NAME` | 80 karakter |
| `HISTORY_LIMIT` | 100 entri |
| `REDIRECT_LIMIT` | 10 |
| `DEFAULT_GROUP` | `"General"` |

---

## 5. Perilaku HTTP

### 5.1 URL dan Params

- `url` adalah base URL. Params **tidak** di-parse balik dari URL.
- Saat kirim: parse dengan `reqwest::Url::parse`. Gagal → error, tidak ada network call.
- Untuk setiap baris params dengan `enabled == true` dan `key.trim()` tidak kosong, append berurutan memakai `query_pairs_mut().append_pair(key, value)`.
- Encoding mengikuti `application/x-www-form-urlencoded` (spasi menjadi `+`).
- Jika URL sudah mengandung `?`, params tetap ditambahkan dengan `&`.
- Duplikat key diizinkan dan dipertahankan urutannya.
- Baris dengan key kosong diabaikan saat kirim dan dibuang saat simpan.

### 5.2 Headers

- Baris dengan `enabled == false` atau key kosong diabaikan.
- Nama header dicocokkan case-insensitive untuk default.
- Default: jika body non-kosong dan method `POST`/`PUT`/`PATCH`, tambahkan `Content-Type: application/json` hanya jika user belum menetapkan `Content-Type`.
- Header user menimpa default. Duplikat nama header dari user: baris terakhir menang.
- Nama/nilai header invalid → blokir kirim, tampilkan error.
- User-Agent: `rpost/<CARGO_PKG_VERSION>`.

### 5.3 Body

- Body dikirim hanya untuk `POST`, `PUT`, `PATCH`.
- `GET`, `DELETE`, `HEAD`, dan `OPTIONS` mengabaikan body.
- `F6` mengganti `BodyMode`: `Raw` atau `Multipart`.
- `Raw`: JSON/teks seperti sebelumnya.
- `Multipart`: body diedit sebagai teks, satu part per baris:
  - `name=value` → text part.
  - `name=@/path/file` → file part; file dibaca saat kirim.
  - Baris kosong dan `# komentar` diabaikan.
  - Nama field kosong, format salah, file tidak terbaca, atau tidak ada part → blokir kirim dengan error.
  - Boundary dan `Content-Type: multipart/form-data` dibuat otomatis oleh reqwest.
- Jika body non-kosong dan `Content-Type` efektif mengandung `application/json`:
  - Parse dengan `serde_json::from_str::<serde_json::Value>`.
  - Gagal → blokir kirim, tampilkan `JSON body tidak valid: <error>`.
- Jika user menetapkan `Content-Type` non-JSON, body dikirim mentah tanpa validasi.
- Body kosong selalu valid.
- `Ctrl+F` saat fokus/edit Body mem-parse JSON dan mengganti isi dengan pretty-print 2 spasi; body valid ditandai dirty. JSON invalid/kosong → banner error, isi tidak berubah.

### 5.4 Eksekusi

Client dibuat sekali saat startup:

```rust
Client::builder()
    .timeout(request_timeout())
    .redirect(reqwest::redirect::Policy::limited(10))
    .user_agent(concat!("rpost/", env!("CARGO_PKG_VERSION")))
    .build()?
```

Alur kirim:

1. Jika pane aktif tidak `Normal` → abaikan. Jika URL kosong → banner error.
2. Parse URL → append params.
3. Bangun headers.
4. Validasi body.
5. Set `mode = Loading`, catat `Instant::now()`, `spawn` task dengan `tab_id`.
6. Task mengirim `(tab_id, ResponseData)` lewat `mpsc`.
7. UI mencari pane dengan `id == tab_id`; set response dan `mode = Normal`.

Pembatalan: `Esc` saat `Loading` meng-abort task pane aktif, set response `"Dibatalkan"`, `mode = Normal`.

### 5.5 Pemrosesan Response

Dilakukan di task async, bukan di UI thread:

1. Baca body per chunk hingga `MAX_RESPONSE_BYTES`; lebih dari itu set `truncated = true`.
2. `size_bytes` = jumlah byte yang dibaca (setelah dekompresi gzip).
3. `duration_ms` = waktu dari sebelum `send()` sampai chunk terakhir dibaca/dipotong.
4. Status = status final setelah redirect.
5. Klasifikasi:
   - Body valid UTF-8:
     - Jika `Content-Type` mengandung `json` (case-insensitive) atau body berhasil di-parse sebagai JSON:
       - Jika `size_bytes <= MAX_PRETTY_BYTES` → `serde_json::to_string_pretty`.
       - Jika lebih besar → teks mentah, `is_json = true`.
     - Selain itu → teks mentah.
   - Body bukan UTF-8 → `is_binary = true`, hex dump maksimum `MAX_BINARY_PREVIEW` byte.
6. Error network/timeout/TLS → `status = None`, `error = Some(pesan)`, `duration_ms` tetap diisi.
7. Timeout memakai `RP_TIMEOUT_SECS` (default 30, rentang 1–3600); pesan timeout menampilkan nilai efektif.

### 5.6 Import curl

Perintah `I` membuka editor multiline. `Ctrl+S`/`F5`/`Ctrl+Enter` memanggil `curl::parse`; hasilnya menjadi tab baru dengan title `Imported`. `Enter` menambah baris baru; `Esc` membatalkan. Parser mendukung:

- `curl` opsional; URL posisional atau `--url`.
- `-X/--request`, `-H/--header`, `-d/--data/--data-raw/--data-binary/--data-urlencode`, `--json`.
- `-F/--form/--form-string` → multipart text/file; `-T/--upload-file` → multipart PUT `file=@path`.
- `-I/--head` → method `HEAD`; `-X HEAD`/`-X OPTIONS` juga didukung.
- `-G/--get` memindahkan data ke params.
- `-u/--user` → `Authorization: Basic ...` (base64 internal).
- `-A/--user-agent`, `-e/--referer`, `-b/--cookie` (hanya `name=value`).
- Kutip tunggal/ganda, escape backslash, line continuation `\` + newline.
- Dialog import berupa editor multiline: paste mempertahankan newline, termasuk body JSON multi-baris.
- Flag umum yang diabaikan: `-s`, `-S`, `-L`, `-k`, `-v`, `-i`, `--compressed`, `--http2`.
- Ditolak dengan pesan: `-K/--config`, data `@file`.
- Body data tanpa header → `Content-Type: application/x-www-form-urlencoded`.
- `--json` → body JSON + `Content-Type: application/json`.
- `-X GET`/`DELETE`/`HEAD`/`OPTIONS` dengan body → error (body akan diabaikan oleh client).
- `-I`/`--head` yang digabung dengan `-X` selain `HEAD` → error.
- URL tanpa scheme → prefix `http://`.

### 5.7 Export curl

- `E` membuat preview perintah curl dari request tab aktif.
- Method ditulis `-X <METHOD>`; URL yang diekspor adalah URL final (params enabled sudah di-append).
- Header enabled + key non-kosong diekspor; duplikat case-insensitive: baris terakhir menang.
- Body hanya untuk POST/PUT/PATCH; jika belum ada `Content-Type`, tambahkan `application/json`.
- Multipart diekspor sebagai `-F` per baris; `Content-Type` dihapus karena boundary dibuat curl.
- Body memakai `--data-raw` agar newline tidak dihapus curl.
- Semua argumen di-shell-quote dengan kutip tunggal; `'` di-escape.
- `Enter` / `c` / `y` menyalin command ke clipboard host via OSC52; `Esc` tutup; `j/k`, `PgUp/PgDn`, `g/G` scroll preview.
- OSC52 membutuhkan dukungan terminal; di bawah tmux perlu `set-clipboard` yang sesuai.
- URL kosong/tidak valid → error, preview tidak dibuka.

---

## 6. Layout

Jika lebar < 60 **atau** tinggi < 24: render `Terminal terlalu kecil (min 60x24)` dan tetap tangani `q`/`Ctrl+C`.

```
Root (vertical):        [ Min(0) body, Length(1) footer ]
├─ body (horizontal):   [ Length(28) sidebar, Min(0) main ]
│  └─ main (vertical):  [ Length(1) request-tab bar,
│                         Percentage(45) request,
│                         Min(8) response ]
│     ├─ request:       inner [ Length(3) method+URL,
│     │                         Length(1) section tabs,
│     │                         Min(0) section content ]
│     └─ response:      inner [ Length(1) meta, Min(0) body ]
└─ footer:              status/kunci kontekstual
```

- Sidebar title: `Collections [All]` atau `Collections [<group>]`.
- Pohon sidebar:
  - Group row: `▾ Group (n)` jika terbuka, `▸ Group (n)` jika tertutup. Group tanpa collection tetap tampil dengan `(0)` dan warna redup.
  - Collection row: indentasi dua spasi, lalu `METHOD name — url`; URL dipotong sesuai lebar.
- Group filter: `[` / `]` saat fokus Sidebar. Urutan: `All`, lalu semua group terurut, termasuk group kosong.
- Sidebar search: baris `Cari:` saat input, `Filter: <query> (Esc hapus)` setelah commit. Saat query aktif, group tanpa hasil disembunyikan.
- Request tab bar: satu tab per `RequestPane`; judul = `current_name` / `draft_title` / `New request`; prefix `* ` jika dirty; spinner di depan jika tab sedang loading.
- Method dan URL adalah dua block ber-border terpisah, masing-masing berjudul `Method` dan `URL`.
- URL kosong dan tidak diedit menampilkan placeholder `https://api.example.com/...`.
- Bagian request: `Params | Headers | Body`.
- Tabel Params/Headers: `[ Length(3) enabled ][ Percentage(40) key ][ Min(0) value ]`.
- Response meta: `200 · 4 ms · 52 B · JSON` atau `ERROR · 30001 ms`.
- Response tab: `Body | Headers`; tab aktif di-highlight.
- Body: scroll vertikal/horizontal; wrap toggle; pencarian baris dengan prompt `Cari:` di bawah body.
- Headers: daftar `Name: Value` dari response, scroll vertikal/horizontal, wrap toggle.
- Saat loading: response lama tetap tampil; meta `⠋ Mengirim…`.
- Footer: status di kiri, hint kunci di kanan.
- Popup:
  - Simpan: `Name` dan `Group` (dua field), hint `Tab ganti field · Enter simpan · Esc batal`.
  - Import: editor multiline curl + hint; `Ctrl+S`/`F5`/`Ctrl+Enter` impor.
  - Export: preview perintah curl + hint copy/scroll.
  - Pindah group: daftar group + `+ Group baru…`, atau input group baru.
  - Rename group/collection: input nama baru.
  - Riwayat: daftar request, status, durasi, URL; hint buka/hapus/scroll.
  - Konfirmasi: hapus collection/group, timpa collection, hapus semua riwayat, tutup tab, tutup tab lain, keluar.

Warna:

| Elemen | Warna |
|---|---|
| 1xx / 2xx / 3xx / 4xx / 5xx | `Blue` / `Green` / `Cyan` / `Yellow` / `Red` |
| Error / tanpa status | `Red` |
| Border fokus | `Cyan` |
| Border edit | `Yellow` |
| Border tidak fokus | `DarkGray` |
| Status sukses / info / error | `Green` / `Gray` / `Red` |
| Loading | `Yellow` |

---

## 7. Mode & Keybindings

### 7.1 Mode

- `PaneMode` dimiliki **per tab**: `Normal`, `Editing(target)`, `Loading`.
- `SaveDialog`, `ImportDialog`, `ExportDialog`, `History`, `Help`, dan `Confirm` adalah overlay global dan menang atas keybinding pane.
- `Ctrl+C` keluar dari mana pun, meng-abort semua request, dan merestore terminal.
- `q` hanya di `Normal` tanpa overlay.
- `Esc`: `Editing` → commit + `Normal`; `Loading` → abort; `Confirm` → batal; `SaveDialog`/`ImportDialog` → batal; `Normal` → no-op.

### 7.2 Normal — global

| Kunci | Aksi |
|---|---|
| `Tab` / `Shift+Tab` | Siklus fokus: Sidebar → Method → Url → Sections → RequestContent → Response |
| `Ctrl+S` / `F5` | Kirim request tab aktif |
| `s` | Buka dialog simpan |
| `q` | Keluar |
| `n` | Tab request baru (blank) |
| `D` | Duplikasi tab aktif sebagai request baru yang dirty |
| `x` atau `Ctrl+W` | Tutup tab aktif; jika dirty, konfirmasi dulu; jika habis, buat tab blank |
| `X` | Tutup semua tab lain; konfirmasi jika ada tab lain yang dirty |
| `q` | Keluar; jika ada tab dirty, konfirmasi dulu |
| `I` | Buka dialog import curl |
| `E` | Buka preview export curl |
| `H` | Buka/tutup riwayat request |
| `A` | Buka dialog Auth |
| `S` | Buka dialog Settings |
| `W` | Simpan raw response body ke file |
| `P` | Import Postman Collection |
| `F6` | Toggle body Raw/Multipart |
| `/` (riwayat) | Cari URL/method/status/error |
| `y` | Copy URL/body/response sesuai fokus (OSC52) |
| `?` | Buka/tutup overlay bantuan |
| `Ctrl+Left` / `Ctrl+Right` | Tab request sebelumnya / berikutnya |
| `Ctrl+Shift+Left` / `Ctrl+Shift+Right` | Geser tab aktif ke kiri/kanan |
| `Ctrl+PageUp` / `Ctrl+PageDown` | Alias tab sebelumnya / berikutnya |
| `Esc` | No-op |

### 7.3 Normal — per fokus

| Fokus | Kunci | Aksi |
|---|---|---|
| Sidebar | `Up`/`Down`, `j`/`k` | Pindah item |
| Sidebar | `Ctrl+U` / `Ctrl+D` | Pindah halaman 10 baris |
| Sidebar | `Enter` / `Space` | Group: buka/lipat. Collection: buka/reuse tab |
| Sidebar | `Left`/`Right`, `h`/`l` | Group: lipat/buka. `Left` pada collection: pilih parent group |
| Sidebar | `/` | Cari collection berdasarkan nama/URL/method/group |
| Sidebar | `Esc` | Hapus filter pencarian sidebar |
| Sidebar | `d` | Collection: konfirmasi hapus. Group kosong: konfirmasi hapus group. Group berisi: error |
| Sidebar | `r` | Rename group atau collection terpilih |
| Sidebar | `c` | Duplikasi collection terpilih |
| Sidebar | `o` | Urutkan collection dalam group terpilih secara alfabetis |
| Sidebar | `O` | Urutkan semua group secara alfabetis |
| Sidebar | `Shift+Up` / `Shift+Down` | Geser urutan collection di dalam group atau urutan group |
| Sidebar | `g` | Dialog pindah group (hanya pada collection) |
| Sidebar | `[` / `]` | Siklus filter group, termasuk group kosong |
| Method | `Left`/`Right`, `m` | Siklus method: GET → POST → PUT → PATCH → DELETE → HEAD → OPTIONS → GET |
| Url | `i`/`Enter` | Edit URL |
| Url | `m` | Siklus method |
| Sections | `Left`/`Right`, `h`/`l` | Pindah Params/Headers/Body |
| Sections | `Enter` | Fokus ke konten |
| Params/Headers | `Up`/`Down` | Pindah baris |
| Params/Headers | `Left`/`Right` | Pindah kolom Key/Value |
| Params/Headers | `i`/`Enter` | Edit sel |
| Params/Headers | `a` | Tambah baris (enabled) |
| Params/Headers | `d` | Hapus baris |
| Params/Headers | `Space` | Toggle enabled |
| Params/Headers | `Shift+Up` / `Shift+Down` | Geser urutan baris |
| Body | `i`/`Enter` | Mulai edit body |
| Body | `Ctrl+F` | Format JSON body |
| Body | `F6` | Toggle Raw/Multipart |
| Body (tidak edit) | `j`/`k`, `PgUp`/`PgDn`, `g`/`G` | Scroll preview |
| Response | `j`/`k`, `PgUp`/`PgDn`, `g`/`G` | Scroll vertikal |
| Response | `h`/`l` | Scroll horizontal (wrap off) |
| Response | `w` | Toggle wrap |
| Response | `v` | Toggle Body/Headers |
| Response | `/` | Buka prompt pencarian body |
| Response | `n` / `N` | Hasil pencarian berikutnya/sebelumnya |
| Response | `Esc` | Hapus pencarian |
| Confirm | `y`/`Enter` / `n`/`Esc` | Konfirmasi / batal |

### 7.4 Editing

| Target | Kunci | Aksi |
|---|---|---|
| URL / sel tabel | Karakter, `Backspace`, `Delete`, `Left`/`Right`, `Home`/`End` | Diedit oleh `tui-input` |
| URL / sel tabel | `Enter` | Commit, kembali `Normal` |
| URL / sel tabel | `Esc` | Commit, kembali `Normal` |
| URL | `Tab` / `Shift+Tab` | Commit, fokus Sections / Method |
| Sel tabel | `Tab` / `Shift+Tab` | Commit, kolom berikutnya/sebelumnya; dari `Value` baris terakhir → `Normal` |
| Body | Semua kunci teks, `Enter` | Diedit oleh `TextArea`; `Enter` = baris baru |
| Body | `Ctrl+F` | Format JSON body tanpa keluar mode edit |
| Body | `Esc` | Commit, kembali `Normal` |
| Body | `Tab` | Commit, fokus Sections |
| Semua | `Ctrl+S` / `F5` | Commit lalu kirim |
| Semua | `Ctrl+C` | Keluar aplikasi |

`Esc` menyimpan buffer, bukan rollback. Saat masuk edit sel, isi sel disalin ke `cell_editor`; saat commit ditulis balik.

### 7.5 Dialog simpan

- `s` → `SaveDialog` dengan `Name` (prefill `current_name`) dan `Group` (prefill group pane / `General`).
- `Tab`/`Shift+Tab` ganti field; `Enter`/`Ctrl+S` simpan; `Esc` batal.
- Nama di-trim; kosong atau > 80 karakter → error, tetap di dialog.
- Group di-trim; kosong → `General`.
- Nama belum ada → tambah koleksi.
- Nama sama dengan `current_name` → timpa di tempat.
- Nama sudah ada tapi berbeda → `Confirm(OverwriteCollection)`; `y` timpa, `n`/`Esc` kembali ke dialog.
- Berhasil → set `current_name` + `group`, persist, filter sidebar ke `All`, pilih item, banner sukses.

### 7.6 Pindah group dari sidebar

- `g` pada Sidebar membuka `MoveDialog` untuk koleksi terpilih.
- Mode picker menampilkan group unik terurut + `+ Group baru…`; group saat ini ditandai `(sekarang)`.
  - `Up`/`Down` atau `j`/`k` memilih; `Enter` menerapkan; `n` langsung ke input group baru; `Esc` batal.
  - Memilih `+ Group baru…` membuka mode input.
- Mode input: ketik nama group; `Enter` pindah; `Esc` kembali ke picker.
- Group kosong → `General`. Jika group sama dengan saat ini → status `Group tidak berubah`.
- Pindah memperbarui `collection.group` + `updated_at`, `pane.group` untuk tab yang memuat koleksi tersebut, lalu persist.
- Group lama dan group baru ditambahkan ke daftar group eksplisit; group lama tetap tampil meskipun menjadi kosong.
- Seleksi sidebar menyesuaikan filter: item dipilih jika masih terlihat; jika tidak, selection dijepit.

### 7.7 Import curl

- `I` membuka editor multiline berisi perintah curl.
- Paste mempertahankan newline; line continuation `\` + newline dan body multi-baris diteruskan ke parser.
- `Ctrl+S` / `F5` / `Ctrl+Enter` mem-parse dan membuat tab `Imported`.
- `Enter` menambah baris baru; `Esc` batal.
- Jika parse gagal, pesan error muncul di footer dan editor tetap terbuka.

### 7.8 Mouse

Mouse aktif setelah terminal init; capture dimatikan saat keluar/panic.

| Area | Klik kiri | Wheel |
|---|---|---|
| Group di sidebar | Buka/lipat | Pindah baris |
| Collection di sidebar | Buka/reuse tab | Pindah baris |
| Tab request | Pindah tab aktif | — |
| Drag tab request | Geser urutan tab | — |
| Drag group sidebar | Geser urutan group | — |
| Drag collection sidebar | Geser urutan collection di group yang sama | — |
| Drag collection ke group | Pindahkan collection ke group target | — |
| Block Method | Fokus Method | — |
| Block URL | Fokus + mulai edit URL | — |
| Tab Params/Headers/Body | Pilih bagian + fokus konten | — |
| Baris tabel kolom `on` | Toggle enabled | Pindah baris |
| Sel tabel Key/Value | Pilih baris + mulai edit sel | Pindah baris |
| Body | Fokus + mulai edit body | Scroll 3 baris |
| Response | Fokus Response | Scroll 3 baris |

- Klik/drag saat ada overlay (`Save`, `Import`, `Move`, `Confirm`, `History`, `Help`, rename) diabaikan.
- Drag collection ke group row memindahkan `collection.group` + `pane.group` tab terkait dan menyimpan; pilihan `g` tetap tersedia untuk keyboard.
- Drag saat pencarian sidebar aktif ditolak dengan pesan filter.
- Klik saat pane `Loading` tidak memulai edit; fokus/tab tetap bisa dipindah.
- Klik pada area edit lain akan meng-commit edit yang sedang aktif lebih dulu.

### 7.9 Export curl

- `E` membuka preview perintah curl.
- `Enter`/`c`/`y` menyalin ke clipboard via OSC52.
- `j/k`, `PgUp/PgDn`, `g/G` scroll; `Esc` tutup.
- Setelah sukses, footer menampilkan `Curl disalin ke clipboard`.
- Tidak ada file yang ditulis.

### 7.10 Response headers & search

- `v` mengganti tampilan `Body`/`Headers`; scroll direset saat ganti.
- Header disimpan dalam urutan diterima dan ditampilkan `Name: Value`.
- `y` pada tampilan Headers menyalin seluruh header; pada Body menyalin response.
- `/` membuka prompt `Cari:` (case-insensitive) dan selalu beralih ke Body.
- `Enter` menjalankan pencarian; baris yang cocok di-highlight; hasil pertama langsung di-scroll.
- `n`/`N` berpindah hasil; status menampilkan `posisi/total`.
- `Esc` menghapus pencarian/highlight. Response error tidak bisa dicari.

### 7.11 Bantuan

- `?` membuka overlay keybindings.
- `j/k`, `PgUp/PgDn`, `g/G` scroll.
- `Esc` atau `?` menutup.
- Overlay bersifat read-only dan tidak mengubah state request.

### 7.12 Tab safety, duplikasi, dan tutup tab lain

- Tab dirty ditandai `* ` pada judul.
- Edit builder (URL, method, params, headers, body, toggle, paste) menandai dirty.
- Simpan koleksi atau muat koleksi membersihkan dirty.
- `D` menduplikasi builder tab aktif sebagai tab baru: `current_name` kosong, title `... (copy)`, dirty.
- `x`/`Ctrl+W` menutup tab; jika dirty muncul konfirmasi `Tutup tab`.
- `q` keluar; jika ada tab dirty muncul konfirmasi `Keluar`. `Ctrl+C` tetap keluar paksa.
- Menutup tab terakhir membuat tab blank dengan id baru (menghindari tabrakan hasil HTTP lama).

### 7.13 Pencarian sidebar

- `/` saat fokus Sidebar membuka input `Cari:`; filter berjalan live saat mengetik.
- Pencarian case-insensitive pada nama collection, URL, method, dan nama group.
- Jika nama group cocok, semua collection di group itu ditampilkan.
- Group tanpa hasil disembunyikan selama query aktif; group kosong kembali tampil saat query dihapus.
- `Enter` menyimpan query sebagai filter; `Esc` menghapus filter.
- Selection direset ke baris collection pertama yang terlihat.

### 7.14 Group management & hapus

- Filter group hanya mempengaruhi sidebar; tab terbuka tetap ada.
- `r` pada group row membuka input rename; nama di-trim, kosong atau > 80 karakter ditolak.
- Rename ke nama yang sudah ada ditolak (tidak merge).
- Rename memperbarui semua collection di group, `pane.group` tab yang memuatnya, daftar group eksplisit, expanded set, dan group filter jika cocok; lalu persist.
- `d` pada group kosong meminta konfirmasi hapus; group berisi ditolak dengan pesan jumlah collection.
- Hapus group menghapus dari daftar eksplisit dan expanded set; filter kembali ke `All` jika group itu sedang difilter.
- `d` pada collection menghapus koleksi terpilih. Jika koleksi itu terbuka di tab mana pun, `current_name` tab tersebut menjadi `None`; builder tidak berubah.
- Setiap perubahan langsung disimpan atomik. Gagal simpan → banner error; state in-memory tetap.

### 7.15 Riwayat request

- Setiap request dicatat saat dikirim: `id`, timestamp, method, URL, params, headers, body.
- Saat response/abort datang, entry yang sama di-update dengan status, durasi, dan error.
- Maksimal 100 entri; entri tertua dibuang.
- `H` membuka overlay; entri terbaru terpilih. `j/k`, `PgUp`/`PgDn`, `g`/`G` memilih.
- Tiap baris menampilkan method, status, durasi, usia relatif (`12s`, `3m`, `2h`, `4d`), dan URL.
- `/` membuka input `Cari:`; filter live case-insensitive pada URL, method, status, dan error. `Enter` menyimpan filter, `Esc` menghapus filter; selection pindah ke hasil pertama.
- `Enter` membuka entry terpilih sebagai tab baru bertitel `History`, bertanda tidak dirty, fokus URL; response tidak ikut dipulihkan. Index yang dipakai adalah index pada daftar hasil filter.
- `d` menghapus entry asli yang sedang terpilih di daftar hasil filter.
- `d` menghapus entry terpilih; `D` meminta konfirmasi untuk menghapus semua riwayat; `Esc`/`H` menutup overlay.
- Daftar disimpan langsung dan atomik ke `history.json` setiap kali request dicatat, selesai, di-abort, atau dihapus. Gagal simpan → banner error.
- Status belum selesai tampil `—`; request error tampil `ERR`.

### 7.16 Rename collection

- `r` pada collection row membuka input nama yang sudah terisi nama saat ini.
- Nama di-trim; kosong atau > 80 karakter ditolak.
- Nama yang sudah dipakai collection lain ditolak (unik case-sensitive).
- Nama sama → dialog ditutup tanpa perubahan.
- Rename memperbarui `collection.name`, `updated_at`, dan `current_name` semua tab yang memuat collection tersebut; builder, dirty flag, dan response tidak berubah.
- Persist atomik; selection tetap mengikuti filter sidebar jika row masih terlihat, jika tidak di-clamp.
- Status sukses: `Collection diganti: <lama> → <baru>`.

### 7.17 Duplikasi collection

- `c` pada collection row menyalin collection tanpa membuka tab.
- Nama copy: `<nama> (copy)`, lalu `<nama> (copy 2)`, dst sampai unik.
- Base nama dipotong bila perlu agar total tetap ≤ 80 karakter.
- Semua field disalin: method, URL, params, headers, body, group; `updated_at` diperbarui.
- Persist atomik; selection pindah ke collection hasil salinan bila terlihat.
- Status sukses: `Collection disalin: <nama>`.

### 7.18 Urutan collection & group

- `Shift+Up`/`Shift+Down` pada collection row menukar posisi dengan collection tetangga di group yang sama.
- `Shift+Up`/`Shift+Down` pada group row menukar posisi group dengan group tetangga.
- Batas atas/bawah → no-op.
- Tidak tersedia saat pencarian sidebar aktif; tampilkan pesan untuk menghapus filter.
- Urutan collection disimpan di `collections.json` sesuai urutan array; `updated_at` collection yang digeser diperbarui.
- Urutan group disimpan di array `groups` dan dipertahankan saat load/save; rename group mempertahankan posisinya.
- Selection mengikuti item yang digeser.

### 7.19 Urutkan collection

- `o` pada collection row mengurutkan semua collection di group itu; `o` pada group row mengurutkan group tersebut.
- Urutan case-insensitive; jika sama, nama asli menjadi tie-breaker.
- Tidak tersedia saat pencarian sidebar aktif.
- Hanya mengubah urutan array `collections`; field lain dan `updated_at` tidak berubah.
- Selection tetap pada collection yang sama; jika dipanggil dari group row, selection tetap di group.
- Status sukses: `Collection di group '<nama>' diurutkan`.

### 7.20 Urutkan group

- `O` mengurutkan semua group secara alfabetis, termasuk group kosong.
- Case-insensitive; nama asli sebagai tie-breaker.
- Tidak tersedia saat pencarian sidebar aktif.
- Hanya mengubah array `groups`; collection dan `updated_at` tidak berubah.
- Selection tetap pada group/collection yang sama bila masih terlihat.
- Status sukses: `Group diurutkan`.

### 7.21 Auth UI

- `A` membuka dialog Auth dengan `Kind`, field sesuai kind, dan `Location` untuk API key.
- Kind: `None`, `Basic`, `Bearer`, `API key`.
- Basic mengisi `Authorization: Basic base64(username:password)`.
- Bearer mengisi `Authorization: Bearer <token>`.
- API key mengisi header `key: value` atau menambah/mengganti query param `key=value`.
- Sebelum menyimpan auth, semua header `Authorization` lama dihapus; Basic/Bearer menulis ulang satu header.
- Bearer tanpa token dan API key tanpa nama key ditolak; dialog tetap terbuka.
- Perubahan langsung menandai tab dirty dan tersimpan lewat collection/session/history karena auth direpresentasikan sebagai header/param.
- Saat dialog dibuka, Basic/Bearer diinferensi dari header `Authorization`; API key tidak dapat diinferensi dan dimulai dari field kosong.
- OAuth2, cookie jar, dan penyimpanan auth terpisah tetap non-goal.

### 7.22 Multipart body

- `F6` mengganti body mode `Raw` ↔ `Multipart`; tab menjadi dirty.
- Judul panel menampilkan `Body · Raw` atau `Body · Multipart`.
- Format baris:
  - `name=value`
  - `name=@/path/file`
  - `# komentar` / baris kosong diabaikan.
- File dibaca dari path relatif cwd saat request dikirim. File tidak dibaca saat mengetik.
- Kirim multipart hanya untuk `POST`/`PUT`/`PATCH`.
- Error format/file kosong/tidak ada part memblokir request dan tampil di response.
- Import `curl -F`/`-T` mengisi body mode Multipart; export menghasilkan `-F`.
- Response download/simpan file tetap non-goal.

### 7.23 Settings

- `S` membuka overlay Settings.
- Field: `Timeout (detik)`, `Batas riwayat`, `Highlight JSON`.
- Timeout valid 1–3600; batas riwayat 1–1000.
- `Tab`/`Up`/`Down` pindah field; `Space`/`Left`/`Right` toggle highlight; `Enter` simpan; `Esc` batal.
- Nilai diterapkan langsung: timeout request berikutnya, pemotongan history, dan highlighting.
- Disimpan atomik ke `settings.json`.
- `RP_TIMEOUT_SECS` mengoverride timeout dari settings saat startup; settings overlay mengubah nilai runtime dan file.
- Settings korup → backup `settings.json.corrupt-<epoch_ms>` + default + warning.
- Plugin system dan halaman settings lanjutan tetap non-goal.

### 7.24 JSON syntax highlighting

- Response body JSON di-highlight jika `highlight_json = true` dan tidak ada pencarian aktif.
- Request body preview di-highlight jika JSON valid, mode Raw, dan highlighting aktif.
- Warna: key `Cyan` bold, string `Green`, angka `Yellow`, `true`/`false`/`null` `Magenta`, punctuation `DarkGray`.
- Mode edit body tetap plain text; highlighting hanya pada preview/response.
- Pencarian response memakai highlight pencarian dan menonaktifkan syntax highlight sementara.

### 7.25 Simpan response

- `W` membuka dialog path jika tab punya response tanpa error.
- Path awal: `rpost-response-<epoch_ms>.json|txt|bin` sesuai tipe response.
- `Enter` menulis isi body mentah (`raw_body`) ke path; `Esc` batal.
- Response truncated tetap disimpan dan status menandai `(dipotong)`.
- Binary disimpan apa adanya.
- Error tulis file → banner error; dialog tetap terbuka.
- Tidak ada response atau response error → status info, dialog tidak dibuka.

### 7.26 Import Postman

- `P` membuka dialog path JSON Postman Collection v2.1.
- Folder Postman menjadi group; folder bertingkat menjadi group path `Parent / Child`.
- Request top-level memakai group `General`.
- Method, URL/query, headers, body raw/formdata/urlencoded, dan auth Basic/Bearer/API key dipetakan.
- Formdata menjadi mode Multipart (`key=value`, `key=@src`); urlencoded menjadi raw `key=value&...`.
- Nama collection yang bentrok diberi suffix ` (import)` / ` (import N)`; nama dibatasi 80 karakter.
- Request tanpa URL atau dengan method tidak dikenal dilewati dan dihitung di status.
- File invalid/non-Postman → banner error; data lama tidak berubah.
- Import langsung disimpan atomik; group kosong dari folder tetap ditambahkan.
- Export Postman/OpenAPI tetap non-goal.

---

## 8. Storage

### 8.1 Resolusi path (deterministik)

1. Argumen CLI `--config PATH` — path file penuh.
2. `RP_CONFIG` — path file penuh.
3. `XDG_CONFIG_HOME` → `<XDG_CONFIG_HOME>/rpost/collections.json`.
4. `HOME` → `<HOME>/.config/rpost/collections.json`.
5. Fallback → `./collections.json`.

- CLI hanya menerima bentuk `--config PATH`; `--config=PATH` tidak didukung.
- `--config` tanpa value → error exit `2`, sebelum client/terminal dibuat.
- Tanpa `--config`, `storage::resolve_path` menerima `RP_CONFIG`, `XDG_CONFIG_HOME`, dan `HOME` sebagai parameter pure.
- `session.json`, `history.json`, dan `settings.json` memakai direktori yang sama dengan collections yang dipilih.

### 8.2 Schema

```json
{
  "version": 1,
  "groups": ["Demo", "Other", "Empty"],
  "collections": [
    {
      "name": "Get users",
      "group": "Demo",
      "method": "GET",
      "url": "https://api.example.com/users",
      "params": [{ "key": "page", "value": "1", "enabled": true }],
      "headers": [{ "key": "Accept", "value": "application/json", "enabled": true }],
      "body": "",
      "body_mode": "raw",
      "updated_at": 1765000000000
    }
  ]
}
```

- `groups` adalah daftar group eksplisit; group kosong di sini tetap ditampilkan. Saat save, nilai ini digabung dengan `group` milik semua collection, di-trim, dan di-dedup dengan urutan pertama dipertahankan.
- `group` opsional saat load; default `General`. Group kosong setelah trim → `General`.
- `method` uppercase.
- `enabled` default `true`.
- `updated_at` epoch milliseconds, diisi saat simpan.
- Urutan koleksi = insertion; update tidak memindahkan posisi.
- Nama unik case-sensitive; duplikat saat load: entri terakhir menang.
- Entri dengan method tidak dikenal / nama kosong: dilewati.
- Baris params/headers dengan key kosong: dibuang saat simpan, diabaikan saat request.

### 8.3 Load

- File tidak ada → daftar kosong, bukan error.
- JSON tidak valid / schema tidak cocok / `version != 1` → rename ke `collections.json.corrupt-<epoch_ms>`, mulai kosong, banner error berisi path backup.

### 8.4 Save koleksi (atomik)

1. `create_dir_all(parent)`.
2. Tulis `collections.json.tmp` dengan `serde_json::to_vec_pretty`.
3. `sync_all()`.
4. `rename` ke path final.
5. Gagal → hapus `.tmp` jika ada, banner error.

### 8.5 Session file

- Path: `session.json` di direktori yang sama dengan file collections, termasuk saat `RP_CONFIG` menunjuk file lain.
- Schema:

```json
{
  "version": 1,
  "active_tab": 1,
  "tabs": [
    {
      "method": "POST",
      "url": "https://api.example.com/items",
      "params": [{ "key": "page", "value": "1", "enabled": true }],
      "headers": [{ "key": "Accept", "value": "application/json", "enabled": true }],
      "body": "{\"name\":\"baru\"}",
      "body_mode": "raw",
      "group": "Demo",
      "current_name": null,
      "draft_title": "Draft",
      "section": "Body",
      "dirty": true
    }
  ],
  "expanded_groups": ["Demo"],
  "group_filter": "Demo",
  "sidebar_query": ""
}
```

- Yang disimpan hanya builder + state UI. Response, loading, cursor, mode editing, dan overlay tidak disimpan.
- `current_name` yang tidak lagi ada di collections dihapus dan tab ditandai dirty; `draft_title` dipertahankan.
- `active_tab` di-clamp ke jumlah tab. Session tanpa tab → satu tab blank.
- `expanded_groups` disaring ke group yang masih ada; `group_filter` yang hilang → `None`; field `expanded_groups` tidak ada → semua group terbuka.
- File hilang → mulai tanpa session, bukan error.
- JSON tidak valid / `version != 1` → rename ke `session.json.corrupt-<epoch_ms>`, mulai blank, warning digabung dengan warning collections.
- Save session memakai pola atomik §8.4 dan dilakukan setelah event loop berhenti (keluar normal atau `Ctrl+C`). Gagal simpan → peringatan stderr setelah terminal direstore.
- `session.json` bukan sumber koleksi; perubahan koleksi tetap disimpan ke `collections.json`.

### 8.6 History file

- Path: `history.json` di direktori yang sama dengan `collections.json`.
- Schema: `{ "version": 1, "entries": [HistoryEntry...] }`; entry berisi `id`, `timestamp`, `method`, `url`, `params`, `headers`, `body`, `status`, `duration_ms`, `error`.
- File hilang → daftar kosong. JSON tidak valid / versi tidak didukung → backup `history.json.corrupt-<epoch_ms>`, mulai kosong, warning digabung dengan warning file lain.
- Save memakai pola atomik §8.4. App membatasi 100 entri terbaru.
- `history.json` bukan sumber koleksi/session.

### 8.7 Settings file

- Path: `settings.json` di direktori yang sama dengan collections.
- Schema:

```json
{
  "version": 1,
  "timeout_secs": 30,
  "history_limit": 100,
  "highlight_json": true
}
```

- File hilang → default (30 detik, 100 history, highlight aktif).
- Invalid/versi tidak didukung → backup `settings.json.corrupt-<epoch_ms>`, default, warning.
- Nilai di-clamp saat dipakai: timeout 1–3600, history 1–1000.
- Save atomik memakai pola §8.4.

---

## 9. Event Loop & Terminal

### 9.1 Terminal guard

- `try_init` crossterm: raw mode + alternate screen + panic hook yang merestore terminal.
- Jika `try_init` gagal, panggil `restore()` sebelum return error.
- Setelah loop (normal/error), panggil `restore()`.
- Setelah init: `EnableMouseCapture` + `EnableBracketedPaste`; sebelum restore dan pada panic hook: `DisableBracketedPaste` + `DisableMouseCapture`.
- Panic hook baru membungkus hook ratatui: matikan mouse capture, lalu panggil hook sebelumnya.
- Tampilkan kursor hanya saat ada input aktif (`Editing`, `SaveDialog`, `ImportDialog`, `MoveDialog` mode input).

### 9.2 Loop

```rust
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = http::build_client()?;
    let loaded = storage::load(&storage::default_path());
    let mut app = App::new(store_path, loaded.collections, loaded.groups, loaded.warning);
    let mut terminal = ratatui::try_init()?;
    let result = run(&mut terminal, &client, &mut app).await;
    ratatui::restore();
    result
}

async fn run(...) -> anyhow::Result<()> {
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        if app.needs_cursor() { terminal.show_cursor()?; } else { terminal.hide_cursor()?; }
        terminal.draw(|f| ui::draw(f, app))?;
        tokio::select! {
            maybe_ev = events.next() => match maybe_ev {
                Some(Ok(ev)) => app.handle_event(&ev, &client, &tx),
                Some(Err(e)) => return Err(e.into()),
                None => break,
            },
            Some((tab_id, response)) = rx.recv() => app.handle_response(tab_id, response),
            _ = tick.tick() => app.tick(),
        }
        if app.quit { break; }
    }
    app.abort_all();
    Ok(())
}
```

- Sebelum spawn, `send` mencatat `HistoryEntry` dari `RequestSpec`; setelah response/abort, entry di-update.
- `EventStream` butuh `futures::StreamExt`.
- `tokio::spawn` membawa snapshot request + `tab_id`; simpan `AbortHandle` per pane.
- Tick 100 ms untuk spinner dan expiry status message.
- Redraw setiap event/tick.
- Body cursor memakai `TextArea::screen_cursor`; input line memakai `visual_scroll`/`visual_cursor`.

### 9.3 Status message

- Sukses/info: hilang setelah 3 detik.
- Error: bertahan sampai diganti.
- Ditampilkan di footer kiri; hint kunci di kanan.

---

## 10. Verifikasi

### 10.1 Perintah wajib

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo build
cargo test
```

### 10.2 Unit test minimum

| Modul | Kasus |
|---|---|
| `storage` | Round-trip + group + body_mode; file hilang; file korup → backup; path resolution; legacy file tanpa group → `General`; empty-key rows dibuang; tidak ada `.tmp`; session/history/settings round-trip, missing, dan korup → backup |
| `http` | Params encoding/urutan; default/override `Content-Type`; validasi JSON; GET body diabaikan; format JSON/teks/binary; cap pretty; truncation; parsing timeout; multipart text/file; error format/file |
| `app` | Buka koleksi membuat/reuse tab; close tab menyisakan satu pane; close other tabs; reorder tab; reorder baris params/headers; reorder/sort collection dalam group; sidebar paging; tree row group/collection; collapse/expand; group kosong; filter group; simpan/pindah group; rename/duplikasi collection; format JSON body valid/invalid; auth Basic/Bearer/API key; body mode toggle; settings save/trim; import Postman; overwrite confirm; import membuat tab; restore session tab/state; nama koleksi hilang → dirty; history load/delete/clear-all/filter/status |
| `curl` | Import: `-X` termasuk HEAD/OPTIONS, `-I/--head`, `-H`, `-d`, `--json`, `-G`, `-u`, `-F`, `-T`, kutip/escape, line continuation, body JSON multi-baris, `@file` data ditolak. Export: params, header dedup, default Content-Type, `-F`, `--data-raw`, shell quoting |
| `ui` | Warna status; format ukuran/waktu/usia; render label URL; render tab; error body; min-size; klik URL/tab/sidebar/sel tabel; drag tab/sidebar; wheel response; help/history/auth/settings/save-response overlay; clear-history confirm; rename collection; JSON highlight spans |
| `app` | Copy target URL/body/response/headers; header view; search match/navigation; dirty tracking; duplicate/close/quit confirmation; scroll help; export dialog |

### 10.3 Instalasi

- `sh -n install.sh`.
- Smoke test installer dengan mock release HTTP: download tarball + checksums, verifikasi SHA-256, ekstrak, pasang ke `RP_INSTALL_DIR`, dan binary identik dengan sumber.
- Workflow rilis memakai asset:

```text
rpost-v0.1.3-x86_64-unknown-linux-gnu.tar.gz
rpost-v0.1.3-aarch64-unknown-linux-gnu.tar.gz
rpost-v0.1.3-universal-apple-darwin.tar.gz
checksums.txt
```

### 10.4 Smoke test PTY

| Skenario | Ekspektasi |
|---|---|
| Startup | `Method`, `URL`, `Collections [All]`, `New request` tampil |
| Import curl | `I` → paste → `Ctrl+S` → tab `Imported`, method/URL/behavior terisi |
| Simpan group | `s` → name → Tab → group → Enter → badge `[Group]` di sidebar |
| Tab kedua | `n` → URL → `s` → simpan → dua tab request |
| Filter group | `[`/`]` → title `Collections [<group>]` dan isi berubah |
| Pindah group | `g` → pilih group / `+ Group baru…` → Enter → baris pohon dan file berubah |
| Pohon group | `Enter` di group → child hilang/muncul; group `(0)` tetap tampil |
| Buka + kirim | Enter di sidebar → `Ctrl+S` → `200` + JSON |
| Tutup tab | `x` → tab berkurang, minimal satu tab |
| Abort/timeout | `Esc` → `Dibatalkan`; endpoint menggantung → `Timeout 30 detik`; `RP_TIMEOUT_SECS=1` → `Timeout 1 detik` |
| Ukuran terminal | 50×15 → pesan minimum |
| Import multiline | Paste curl httpbin dengan 4 header + body JSON multi-baris → `Ctrl+S` → semua field benar |
| Export curl | `E` → preview → `Enter` → OSC52 berisi command yang benar; tidak ada file |
| Copy | Fokus URL/body/response → `y` → OSC52 berisi teks yang benar |
| Headers | `v` → tampil header response; `y` copy seluruh header |
| Search | `/` → ketik → Enter → `n/N`; status `1/N` |
| Tab safety | Edit → judul `*`; `x`/`q` meminta konfirmasi; `D` menduplikasi tab |
| Sidebar search | `/` → `beta` → Enter → hanya Beta; Esc → semua group kembali |
| Sidebar paging | `Ctrl+D` → turun 10 baris; `Ctrl+U` → naik 10 baris; tetap di batas |
| Group manage | `r` rename → semua collection pindah nama; `d` pada group kosong → konfirmasi hapus |
| Rename collection | `r` pada collection → nama baru → tab terbuka ikut berubah; nama duplikat ditolak |
| Duplicate collection | `c` → `<nama> (copy)` tampil dan tersimpan; `c` lagi menghasilkan suffix berikutnya |
| Reorder tab | Dua tab → `Ctrl+Shift+Left/Right` → urutan tab berubah dan tersimpan di session |
| Reorder baris | Params `page,limit` → `Shift+Down` → `limit,page`; tab dirty |
| Reorder collection | Beta → `Shift+Up` → Beta sebelum Alpha; file berubah |
| Reorder group | `Shift+Down` pada Demo → Other sebelum Demo; file berubah |
| Sort collection | Gamma, alpha, Beta → `o` → alpha, Beta, Gamma; file berubah |
| Sort group | Gamma, alpha, Beta → `O` → alpha, Beta, Gamma; file berubah |
| Close other tabs | Tiga tab → `X` → hanya tab aktif tersisa; session berisi satu tab |
| Drag tab | Drag tab ketiga ke posisi pertama → urutan berubah |
| Drag sidebar | Drag collection/group ke row lain → urutan berubah; collection ke group → pindah group |
| Format body | Body minified → `Ctrl+F` → pretty JSON dan status `Body JSON diformat`; JSON invalid tidak berubah |
| Session restore | Edit dua tab → keluar → start lagi → tab, URL, dirty, dan tab aktif kembali |
| History | Kirim request → `H` → status/durasi/usia/URL tampil → `/` filter → Enter → tab `History`; restart → entry tetap; `d` menghapus; `D` + `y` menghapus semua |
| Auth | `A` → Bearer/token → Enter → header Authorization; API key header/query tersimpan |
| Multipart | `F6` → body `name=Ada` + `file=@path` → kirim → server menerima multipart + file |
| Settings | `S` → timeout/history/highlight → Enter → `settings.json` berubah |
| Save response | Kirim request → `W` → path → file binary/JSON identik dengan body |
| Postman import | `P` → file JSON → collection/group/request bertambah; nama bentrok diberi suffix |
| HEAD/OPTIONS | Siklus method ke HEAD/OPTIONS → kirim → status benar dan method tercatat di history |
| Help | `?` → overlay `Help · Keybindings`; `Esc` menutup |
| Mouse | Klik URL → ketik → Enter; klik tab section; klik group → collapse; wheel response |
| Restore | Keluar → alt-screen dan mouse capture dilepas |

---

## 11. Instruksi Eksekusi

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
cargo build
cargo run
```

CI menjalankan urutan yang sama di `.github/workflows/ci.yml`.

Rilis dibuat dengan tag `v*`:

```sh
git tag v0.1.3
git push origin v0.1.3
```

`.github/workflows/release.yml` membangun:

- Linux x86_64 dan ARM64 di Ubuntu 22.04 (glibc 2.35+).
- macOS universal (`aarch64` + `x86_64` via `lipo`).
- Tarball berisi binary `rp` + `LICENSE`.
- `checksums.txt` SHA-256.
- GitHub Release berisi tarball + checksums.

---

## 12. Acceptance Criteria

- [ ] Keempat perintah §10.1 lulus.
- [ ] Tepat satu binary: `rp`.
- [ ] Sidebar berbentuk pohon group → collection; `Enter`/`←`/`→` membuka dan melipat group.
- [ ] `Ctrl+U`/`Ctrl+D` menggeser selection sidebar 10 baris dan tidak melewati batas.
- [ ] Group kosong (termasuk group baru) tetap tampil dengan count `(0)` dan bertahan setelah restart.
- [ ] Filter `[`/`]` menyertakan group kosong.
- [ ] `g` di Sidebar memindahkan koleksi ke group yang dipilih atau group baru tanpa membuka tab.
- [ ] `s` menyimpan `Name` + `Group`; group default `General`.
- [ ] `n`, `x`, `Ctrl+Left/Right` mengelola beberapa tab request; `Ctrl+Shift+Left/Right` menggeser urutan tab dan urutan itu bertahan setelah restart; `X` menutup semua tab lain dengan konfirmasi jika dirty.
- [ ] `Shift+Up/Down` menggeser baris params/headers dan mengubah urutan yang dikirim; pada sidebar menggeser collection di dalam group dan urutan group; `o` mengurutkan collection dalam group; `O` mengurutkan group.
- [ ] Membuka koleksi yang sudah terbuka me-reuse tab; koleksi lain membuka tab baru.
- [ ] Method `GET`/`POST`/`PUT`/`PATCH`/`DELETE`/`HEAD`/`OPTIONS` dan URL punya block berlabel sendiri; placeholder URL tampil.
- [ ] `I` mengimpor curl yang didukung dan menolak yang tidak didukung dengan pesan jelas.
- [ ] Setiap tab punya response/loading sendiri; hasil HTTP kembali ke tab asal (`tab_id`).
- [ ] `Esc` saat loading meng-abort hanya tab aktif.
- [ ] Timeout default 30 detik dapat dioverride `RP_TIMEOUT_SECS` (1–3600); settings overlay menyimpan timeout/batas riwayat/highlight; response non-JSON/binary dan min-size tidak membuat panic.
- [ ] Koleksi + group bertahan setelah restart; file korup dipulihkan dengan backup.
- [ ] Tab, builder dirty, tab aktif, expanded group, filter group, dan query sidebar dipulihkan setelah restart.
- [ ] `H` menampilkan riwayat request dengan status/durasi/URL; `/` memfilter riwayat; Enter membuka tab baru; `d` menghapus entry; `D` menghapus semua setelah konfirmasi; riwayat bertahan setelah restart.
- [ ] Terminal kembali normal setelah keluar normal maupun panic, termasuk mouse capture.
- [ ] Klik URL/tab request/tab section/baris tabel/group sidebar, drag tab/baris sidebar termasuk collection ke group, serta wheel response bekerja.
- [ ] `E` menghasilkan perintah curl sesuai request dan menyalinnya ke clipboard via OSC52.
- [ ] `y` menyalin URL/body/response/headers sesuai fokus.
- [ ] `v` menampilkan response headers; `/` + `n/N` mencari body.
- [ ] Tab dirty bertanda `*`; tutup/keluar meminta konfirmasi; `D` menduplikasi tab.
- [ ] `/` memfilter sidebar berdasarkan nama/URL/method/group; `Esc` menghapus filter.
- [ ] `r` me-rename group beserta semua collection-nya atau collection terpilih; `c` menduplikasi collection dengan nama unik; `d` menghapus group kosong setelah konfirmasi.
- [ ] `Ctrl+F` memformat JSON body valid dan menolak JSON invalid/kosong tanpa mengubah isi.
- [ ] `?` menampilkan overlay bantuan dan bisa ditutup dengan `Esc`/`?`.
- [ ] `A` mengisi Basic/Bearer/API key ke header/parameter tanpa menyimpan auth terpisah.
- [ ] `F6` + format `name=value`/`name=@path` mengirim multipart dan file; import `-F/-T` serta export `-F` bekerja.
- [ ] `S` menyimpan timeout, batas riwayat, dan toggle highlight ke `settings.json`.
- [ ] Response/body preview JSON menampilkan syntax highlighting saat diaktifkan.
- [ ] `W` menyimpan raw response body (termasuk binary/truncated) ke path yang dipilih.
- [ ] `P` mengimpor Postman Collection v2.1: folder→group, request/header/body/auth, dan collision name.
- [ ] CI menjalankan fmt, clippy, test, dan build.
- [ ] Tag `v0.1.3` menghasilkan release Linux x86_64 + ARM64 + macOS universal + `checksums.txt`.
- [ ] `curl -fsSL .../install.sh | sh` memasang `rp` ke `~/.local/bin` setelah verifikasi checksum.


---

## 13. Distribusi

- Versi rilis: `0.1.3`; tag: `v0.1.3`.
- Installer: `install.sh` di root repo.
- Mendukung:
  - Linux x86_64, asset `x86_64-unknown-linux-gnu` (glibc 2.35+).
  - Linux ARM64, asset `aarch64-unknown-linux-gnu` (glibc 2.35+).
  - macOS universal, asset `universal-apple-darwin` (Intel + Apple Silicon).
- Default install dir: `$HOME/.local/bin`; override `RP_INSTALL_DIR`.
- Override versi: `RP_VERSION`; override base URL (mirror/testing): `RP_BASE_URL`.
- Installer mengunduh tarball + `checksums.txt`, memverifikasi SHA-256, lalu `install -m 0755`.
- Installer dari `main` mengambil tag terbaru via GitHub API; fallback ke `0.1.3`.
- Release workflow: `.github/workflows/release.yml`, trigger tag `v*`, permission `contents: write`.
