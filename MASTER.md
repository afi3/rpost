# rpost — TUI API Client (Spesifikasi v2)

Dokumen ini adalah **sumber kebenaran tunggal**. Jika implementasi bertentangan dengan dokumen ini, implementasi yang salah. Semua keputusan yang sebelumnya ambigu sudah ditetapkan di sini.

- Package Rust: `rpost`
- Binary: `rp` (hanya satu)
- Target: API client seperti Postman di terminal
- Platform: macOS/Linux (Windows tidak diuji)

---

## 1. Ruang Lingkup & Non-Goals

### 1.1 Yang termasuk v1

- Satu request in-flight pada satu waktu.
- Method: `GET`, `POST`, `PUT`, `PATCH`, `DELETE`.
- Request builder: URL, query params, headers, raw JSON body.
- Response viewer: status, waktu, ukuran, body JSON/teks/binary.
- Koleksi: simpan, muat, timpa, hapus. Persistensi ke satu file JSON lokal.
- Navigasi keyboard penuh (tanpa mouse).

### 1.2 Non-goals v1 (jangan diimplementasikan)

- Auth UI (Bearer/Basic/API key), OAuth, cookie jar.
- Multipart/form-data, upload file, download file.
- Proxy, environment variables, variable interpolation.
- Import/export Postman/OpenAPI, folder/nested collection, riwayat request.
- GraphQL, WebSocket, SSE, HTTP/3, custom CA, toggle verifikasi TLS.
- Syntax highlighting, clipboard, mouse, plugin, pengaturan UI.
- Response headers ditampilkan (hanya status/time/size/body).

---

## 2. Tech Stack & `Cargo.toml`

Versi di bawah adalah versi crates.io per 2026-12-06 dan sudah dicek saling kompatibel. **Jangan menaikkan salah satu tanpa mengecek pasangan `ratatui` / `crossterm` / `ratatui-textarea` / `tui-input`.** `Cargo.lock` wajib di-commit.

```toml
[package]
name = "rpost"
version = "0.1.0"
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
reqwest = { version = "0.13.5", default-features = false, features = ["native-tls", "http2", "json", "gzip"] }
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
| `crossterm` fitur `event-stream` | `EventStream` untuk `tokio::select!` |
| `ratatui-textarea` | Editor multiline untuk Body; versi 0.9.x kompatibel dengan ratatui 0.30 |
| `tui-input` | Line editor untuk URL, sel tabel, dan nama koleksi |
| `reqwest` `native-tls` | macOS memakai Security.framework, tanpa cmake/aws-lc. Linux butuh `libssl-dev` |
| `reqwest` tanpa `system-proxy` | Proxy adalah non-goal; perilaku deterministik |
| `serde` fitur `derive` | Schema storage |

---

## 3. Struktur File

| File | Tanggung jawab |
|---|---|
| `src/main.rs` | `#[tokio::main]`, terminal guard, event loop, wiring channel |
| `src/model.rs` | Tipe bersama: `Method`, `Row`, `Collection`, `ResponseData`, `Focus`, `Mode`, `RequestTab` |
| `src/app.rs` | State `App`, transisi mode, handler key/event, aksi simpan/hapus/kirim |
| `src/ui.rs` | Semua rendering ratatui; tidak mengubah state bisnis |
| `src/http.rs` | Build request, eksekusi async, pemrosesan response |
| `src/storage.rs` | Resolusi path, load/save atomik, recovery file korup |

Aturan dependensi: `model` tidak mengimpor modul lain; `app` boleh mengimpor `model`/`http`/`storage`; `ui` menerima `&mut App` hanya untuk widget state (`ListState`, `TextArea`, `Input`) dan tidak mengubah data request/koleksi; `http` dan `storage` tidak mengimpor `ui`/`app`.

---

## 4. Model Data

### 4.1 Tipe inti

```rust
enum Method { Get, Post, Put, Patch, Delete }
enum Focus { Sidebar, Method, Url, Tabs, RequestContent, Response }
enum Mode {
    Normal,
    Editing(EditTarget),
    Loading,
    Confirm(ConfirmKind),
}
enum EditTarget { Url, ParamCell { row: usize, col: Col }, HeaderCell { row: usize, col: Col }, Body, SaveName }
enum Col { Key, Value }
enum RequestTab { Params, Headers, Body }
enum ConfirmKind { DeleteCollection(usize), OverwriteCollection(String) }

struct Row { key: String, value: String, enabled: bool }
struct Collection {
    name: String,
    method: Method,
    url: String,
    params: Vec<Row>,
    headers: Vec<Row>,
    body: String,
    updated_at: u64, // epoch milliseconds
}
struct ResponseData {
    status: Option<u16>,
    duration_ms: u128,
    size_bytes: usize,
    truncated: bool,
    rendered: String,
    is_json: bool,
    is_binary: bool,
    error: Option<String>,
}
```

### 4.2 State `App`

```rust
struct App {
    focus: Focus,
    mode: Mode,
    method: Method,
    url: Input,                 // tui_input::Input
    params: Vec<Row>,
    headers: Vec<Row>,
    body: TextArea<'static>,    // ratatui_textarea::TextArea
    tab: RequestTab,
    cell_editor: Input,         // buffer untuk sel tabel yang sedang diedit
    edit_pos: Option<(usize, Col)>,
    save_name: Input,
    collections: Vec<Collection>,
    sidebar_state: ListState,
    current_name: Option<String>, // nama koleksi yang dimuat; None = request baru
    response: Option<ResponseData>,
    status: Option<StatusMessage>,
    spinner_tick: usize,
    quit: bool,
    abort_handle: Option<tokio::task::AbortHandle>,
}
struct StatusMessage { text: String, level: StatusLevel, expires_at: Option<Instant> }
enum StatusLevel { Info, Success, Error }
```

Aturan: `current_name` hanya berubah saat memuat koleksi atau menyimpan berhasil. Mengedit builder tidak mengubah `current_name`.

### 4.3 Konstanta

| Konstanta | Nilai |
|---|---|
| `REQUEST_TIMEOUT` | 30 detik (total request) |
| `MAX_RESPONSE_BYTES` | 10 MiB |
| `MAX_PRETTY_BYTES` | 1 MiB |
| `MAX_BINARY_PREVIEW` | 4 KiB |
| `SPINNER_INTERVAL` | 100 ms |
| `SIDEBAR_WIDTH` | 28 kolom |
| `MIN_TERMINAL` | 60 × 20 |
| `MAX_SAVE_NAME` | 80 karakter |
| `REDIRECT_LIMIT` | 10 |

---

## 5. Perilaku HTTP

### 5.1 URL dan Params

- `url` adalah base URL. Params **tidak** di-parse balik dari URL.
- Saat kirim: parse dengan `reqwest::Url::parse`. Gagal → error, tidak ada network call.
- Untuk setiap baris params dengan `enabled == true` dan `key.trim()` tidak kosong, append berurutan memakai `query_pairs_mut().append_pair(key, value)`.
- Encoding mengikuti `application/x-www-form-urlencoded` (spasi menjadi `+`). Ini perilaku yang diuji.
- Jika URL sudah mengandung `?`, params tetap ditambahkan dengan `&`.
- Duplikat key diizinkan dan dipertahankan urutannya.
- Baris dengan key kosong diabaikan saat kirim dan saat simpan.

### 5.2 Headers

- Baris dengan `enabled == false` atau key kosong diabaikan.
- Nama header dicocokkan case-insensitive untuk default.
- Default: jika body non-kosong dan method `POST`/`PUT`/`PATCH`, tambahkan `Content-Type: application/json` **hanya jika** user belum menetapkan `Content-Type` (case-insensitive).
- Header user menimpa default. Duplikat nama header dari user: baris terakhir menang, baris sebelumnya diabaikan (tidak dikirim ganda).
- Nama/nilai header invalid → blokir kirim, tampilkan error.
- User-Agent: `rpost/<CARGO_PKG_VERSION>`.

### 5.3 Body

- Body dikirim hanya untuk `POST`, `PUT`, `PATCH`.
- `GET` dan `DELETE` mengabaikan body (tidak error, tidak dikirim).
- Jika body non-kosong dan `Content-Type` efektif mengandung `application/json`:
  - Parse dengan `serde_json::from_str::<serde_json::Value>`.
  - Gagal → blokir kirim, tampilkan `JSON body tidak valid: <error>`.
- Jika user menetapkan `Content-Type` non-JSON, body dikirim mentah tanpa validasi.
- Body kosong selalu valid.

### 5.4 Eksekusi

Client dibuat sekali saat startup:

```rust
Client::builder()
    .timeout(Duration::from_secs(30))
    .redirect(reqwest::redirect::Policy::limited(10))
    .user_agent(concat!("rpost/", env!("CARGO_PKG_VERSION")))
    .build()?
```

Alur kirim (semua validasi sebelum spawn):

1. Jika `mode == Loading` → abaikan. Jika URL kosong → banner error, tanpa network call.
2. Parse URL → append params.
3. Bangun headers.
4. Validasi body.
5. Set `mode = Loading`, catat `Instant::now()`, `spawn` task.
6. Task mengembalikan `ResponseData` lewat `mpsc`.
7. Di UI: set `response`, `mode = Normal`, `abort_handle = None`.

Pembatalan: `Esc` saat `Loading` memanggil `AbortHandle::abort()`, set `response` ke error `"Dibatalkan"`, `mode = Normal`.

### 5.5 Pemrosesan Response

Dilakukan di task async, bukan di UI thread:

1. Baca body per chunk hingga `MAX_RESPONSE_BYTES`. Jika melebihi, berhenti dan set `truncated = true`.
2. `size_bytes` = jumlah byte yang dibaca (setelah dekompresi gzip).
3. `duration_ms` = waktu dari sebelum `send()` sampai chunk terakhir dibaca/dipotong.
4. Status = status final setelah redirect.
5. Klasifikasi:
   - Body valid UTF-8:
     - Jika `Content-Type` mengandung `json` (case-insensitive) **atau** body berhasil di-parse sebagai JSON:
       - Jika `size_bytes <= MAX_PRETTY_BYTES` → `serde_json::to_string_pretty`.
       - Jika lebih besar → teks mentah, `is_json = true`, tanpa pretty-print.
     - Selain itu → teks mentah.
   - Body bukan UTF-8 → `is_binary = true`, render hex dump maksimum `MAX_BINARY_PREVIEW` byte dengan format `OFFSET  HEX  ASCII`.
6. Error network/timeout/TLS → `status = None`, `error = Some(pesan)`, `rendered` kosong, `duration_ms` tetap diisi.

`ResponseData` yang dikirim ke UI sudah berisi `rendered`; UI tidak melakukan parsing JSON.

### 5.6 Error yang Harus Ditangani

| Kondisi | Perilaku |
|---|---|
| URL tidak valid | Error di panel response, tanpa network call |
| DNS/koneksi/TLS gagal | Error di panel response |
| Timeout 30 s | Error `"Timeout 30 detik"` |
| Body bukan JSON valid | Blokir kirim, banner error |
| Header invalid | Blokir kirim, banner error |
| Response > 10 MiB | Tampilkan yang terbaca + `"(dipotong)"` |
| Response binary | Hex preview + ukuran |
| File storage korup | Backup + mulai kosong + banner |

Tidak boleh ada `panic!`, `unwrap()` pada input user, atau `todo!()`.

---

## 6. Layout

Jika lebar < 60 **atau** tinggi < 20: render satu pesan terpusat `Terminal terlalu kecil (min 60x20)` dan tetap tangani `q`/`Ctrl+C`.

```
Root (vertical):        [ Min(0) body, Length(1) footer ]
├─ body (horizontal):   [ Length(28) sidebar, Min(0) main ]
│  └─ main (vertical):  [ Percentage(45) request, Min(8) response ]
│     ├─ request:       block border; inner [ Length(1) method+url,
│     │                                      Length(1) tab bar,
│     │                                      Min(0) tab content ]
│     └─ response:      block border; inner [ Length(1) meta,
│                                             Min(0) body ]
└─ footer:              status/kunci kontekstual
```

- Sidebar: list koleksi, satu baris per item: `METHOD  name — url`; bagian URL dipotong sesuai lebar. Item terpilih di-highlight. Jika kosong: `Belum ada koleksi (s untuk simpan)`.
- Method + URL: `[ Length(7) method ][ Min(0) URL ]`. Fokus aktif diberi border/warna.
- Tab bar: `Params | Headers | Body`; tab aktif di-highlight; Enter pada tab memindah fokus ke konten.
- Tabel Params/Headers: kolom `[ Length(3) enabled ][ Percentage(40) key ][ Min(0) value ]`. Baris header tabel: `on`, `Key`, `Value`.
- Body: `TextArea` mengisi area, dengan border fokus.
- Response meta: `200 · 123 ms · 4.2 KiB` atau `ERROR · 30001 ms`.
- Saat `Loading`: response lama tetap tampil; meta menampilkan `Mengirim…`, footer kanan `⠋ Mengirim… · Esc batalkan`. Spinner maju setiap tick 100 ms.
- Response body: scroll vertikal/horizontal; wrap bisa di-toggle. Jika belum ada response, tampilkan hint `Ctrl+S untuk mengirim request`.
- Footer: kiri status message (warna sesuai level), kanan hint kunci sesuai mode/fokus.
- Popup simpan/konfirmasi: `Clear` + block terpusat, lebar `min(60, 80% terminal)`.

Warna:

| Elemen | Warna |
|---|---|
| 1xx | `Blue` |
| 2xx | `Green` |
| 3xx | `Cyan` |
| 4xx | `Yellow` |
| 5xx | `Red` |
| Error / tanpa status | `Red` |
| Border fokus | `Cyan` |
| Border tidak fokus | `DarkGray` |
| Status sukses / info / error | `Green` / `Gray` / `Red` |
| Loading | `Yellow` |

---

## 7. Mode & Keybindings

### 7.1 State machine

```mermaid
stateDiagram-v2
  [*] --> Normal
  Normal --> Editing: i / Enter pada target
  Editing --> Normal: Esc (simpan buffer)
  Editing --> Normal: Tab (simpan lalu pindah)
  Normal --> Loading: Ctrl+S / F5
  Editing --> Loading: Ctrl+S / F5 (simpan lalu kirim)
  Loading --> Normal: hasil / error
  Loading --> Normal: Esc (abort)
  Normal --> Confirm: d di Sidebar / nama bentrok saat simpan
  Confirm --> Normal: y / n / Esc
  Normal --> [*]: q / Ctrl+C
```

`Ctrl+C` keluar dari mode apa pun dan tetap merestore terminal. `q` hanya di `Normal`.

Semantik `Esc` per mode: `Editing` → commit buffer lalu `Normal`; `Loading` → abort; `Confirm` → batal; `Normal` → no-op. Pengecualian: `Esc` pada `Editing(SaveName)` **membatalkan** penyimpanan (tidak menulis apa pun).

### 7.2 Normal

| Fokus | Kunci | Aksi |
|---|---|---|
| Global | `Tab` / `Shift+Tab` | Siklus fokus: Sidebar → Method → URL → Tabs → RequestContent → Response |
| Global | `Ctrl+S` / `F5` | Kirim (commit edit aktif lebih dulu) |
| Global | `s` | Buka editor nama koleksi (prefill `current_name`) |
| Global | `q` | Keluar |
| Global | `Esc` | `Normal`: no-op (lihat semantik per mode di §7.1) |
| Sidebar | `Up`/`Down` atau `j`/`k` | Pindah item |
| Sidebar | `Enter` | Muat koleksi; set `current_name` |
| Sidebar | `d` | Konfirmasi hapus koleksi |
| Method | `Left`/`Right` atau `m` | Siklus method: GET → POST → PUT → PATCH → DELETE → GET |
| URL | `i`/`Enter` | Edit URL |
| URL | `m` | Siklus method |
| Tabs | `Left`/`Right` atau `h`/`l` | Pindah tab Params/Headers/Body |
| Tabs | `Enter` | Fokus ke konten tab |
| Params/Headers | `Up`/`Down` | Pindah baris |
| Params/Headers | `Left`/`Right` | Pindah kolom Key/Value |
| Params/Headers | `i`/`Enter` | Edit sel |
| Params/Headers | `a` | Tambah baris kosong (enabled) di bawah baris terpilih; jika tabel kosong, tambah baris pertama |
| Params/Headers | `d` | Hapus baris terpilih (tanpa konfirmasi) |
| Params/Headers | `Space` | Toggle enabled baris terpilih |
| Body | `i`/`Enter` | Mulai edit body |
| Body (tidak edit) | `j`/`k`, `PgUp`/`PgDn`, `g`/`G` | Scroll preview |
| Response | `j`/`k` atau `Up`/`Down` | Scroll satu baris |
| Response | `PgUp`/`PgDn` | Scroll satu layar |
| Response | `g`/`G` | Ke atas / ke bawah |
| Response | `h`/`l` atau `Left`/`Right` | Scroll horizontal (saat wrap off) |
| Response | `w` | Toggle wrap |
| Confirm | `y`/`Enter` | Konfirmasi |
| Confirm | `n`/`Esc` | Batal |

### 7.3 Editing

| Target | Kunci | Aksi |
|---|---|---|
| URL / sel tabel / nama | Karakter, `Backspace`, `Delete`, `Left`/`Right`, `Home`/`End` | Diedit oleh `tui-input` |
| URL / sel tabel / nama | `Enter` | Commit, kembali `Normal` |
| URL / sel tabel | `Esc` | Commit, kembali `Normal` |
| Nama koleksi | `Esc` | Batal simpan, kembali `Normal` (buffer dibuang) |
| URL | `Tab` / `Shift+Tab` | Commit, fokus ke `Tabs` / kembali ke `Method` |
| Sel tabel | `Tab` / `Shift+Tab` | Commit, kolom berikutnya/sebelumnya; dari `Value` baris terakhir → `Normal` (tetap di tabel) |
| Nama koleksi | `Tab` / `Shift+Tab` | Commit dan jalankan alur simpan (sama dengan `Enter`) |
| Body | Semua kunci teks, `Enter` | Diedit oleh `TextArea`; `Enter` = baris baru |
| Body | `Esc` | Commit isi, kembali `Normal` |
| Body | `Tab` | Commit, pindah fokus |
| Semua | `Ctrl+S` / `F5` | Commit, lalu kirim |
| Semua | `Ctrl+C` | Keluar aplikasi |

Catatan:
- `Esc` **menyimpan** buffer, bukan rollback. Tidak ada undo.
- Saat masuk edit sel, isi sel disalin ke `cell_editor`; saat commit, ditulis balik ke baris.
- Sel yang diedit di-highlight; kursor terlihat hanya saat `Editing`.
- `Enter` di Sidebar memuat koleksi; `Enter` di tabel mengedit sel; tidak ada alias ganda.

### 7.4 Simpan & Hapus

- `s` → `Editing(SaveName)`, prefill nama saat ini.
  - Nama di-trim; kosong atau > 80 karakter → banner error, tetap di editor.
  - Nama belum ada → tambah koleksi baru di akhir.
  - Nama sama dengan `current_name` → timpa di tempat.
  - Nama sudah ada tapi berbeda → `Confirm(OverwriteCollection(name))`. `y` menimpa; `n`/`Esc` kembali ke editor nama dengan buffer utuh.
  - Berhasil → `current_name = Some(name)`, banner sukses, kursor sidebar ke item tersebut.
- `d` di Sidebar → `Confirm(DeleteCollection(idx))`; `y` menghapus dan langsung persist. Jika koleksi yang dihapus adalah `current_name`, set `current_name = None`; isi builder tidak berubah. Kursor sidebar dijepit ke item terakhir.
- Setiap perubahan koleksi langsung disimpan atomik. Gagal simpan → banner error; state in-memory tetap.
- Request builder bersifat transien: keluar tidak meminta konfirmasi.

---

## 8. Storage

### 8.1 Resolusi path (deterministik, berurutan)

1. `RP_CONFIG` — dianggap path file penuh.
2. `XDG_CONFIG_HOME` → `<XDG_CONFIG_HOME>/rpost/collections.json`.
3. `HOME` → `<HOME>/.config/rpost/collections.json`.
4. Fallback → `./collections.json`.

Tidak ada ekspansi `~` manual; hanya `HOME`. Fungsi resolusi harus pure dan menerima ketiga nilai sebagai parameter agar bisa diuji tanpa memodifikasi environment global.

### 8.2 Schema

```json
{
  "version": 1,
  "collections": [
    {
      "name": "Get users",
      "method": "GET",
      "url": "https://api.example.com/users",
      "params": [{ "key": "page", "value": "1", "enabled": true }],
      "headers": [{ "key": "Accept", "value": "application/json", "enabled": true }],
      "body": "",
      "updated_at": 1765000000000
    }
  ]
}
```

- `method` diserialisasi uppercase (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`).
- `enabled` default `true` saat load jika field tidak ada.
- `updated_at` = epoch milliseconds, diisi saat simpan.
- Urutan koleksi = urutan insertion; update tidak memindahkan posisi.
- Nama koleksi unik (case-sensitive). Duplikat saat load: entri terakhir menang.
- Entri dengan method tidak dikenal: dilewati.
- Baris params/headers dengan key kosong setelah trim: dibuang saat simpan dan diabaikan saat request.

### 8.3 Load

- File tidak ada → daftar kosong, bukan error.
- JSON tidak valid / schema tidak cocok → rename file ke `collections.json.corrupt-<epoch_ms>`, mulai kosong, banner error berisi path backup.
- `version` selain `1` → diperlakukan sebagai korup.

### 8.4 Save (atomik)

1. `create_dir_all(parent)`.
2. Tulis `collections.json.tmp` dengan `serde_json::to_vec_pretty`.
3. `sync_all()`.
4. `rename` ke path final (atomik pada filesystem yang sama).
5. Gagal di langkah mana pun → hapus `.tmp` jika ada, banner error.

Tidak perlu async; ukuran file dibatasi praktis oleh jumlah koleksi.

---

## 9. Event Loop & Terminal

### 9.1 Terminal guard

- Masuk: `enable_raw_mode()` + `EnterAlternateScreen` + `Hide` cursor awal.
- Pasang panic hook yang merestore terminal sebelum hook sebelumnya.
- `Drop` guard: `disable_raw_mode()`, `LeaveAlternateScreen`, tampilkan cursor.
- Jangan mengaktifkan mouse capture.

### 9.2 Loop

```rust
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _guard = TerminalGuard::new()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
    let client = http::build_client()?;
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let mut app = App::new();
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(100));

    loop {
        tokio::select! {
            maybe_ev = events.next() => match maybe_ev {
                Some(Ok(ev)) => app.handle_event(ev, &client, &tx),
                Some(Err(e)) => return Err(e.into()),
                None => break,
            },
            Some(msg) = rx.recv() => app.handle_http(msg),
            _ = tick.tick() => app.tick(),
        }
        if app.quit { break; }
        terminal.draw(|f| ui::draw(f, &mut app))?;
    }
    Ok(())
}
```

- `EventStream` butuh `futures::StreamExt`.
- Kirim: `tokio::spawn` dengan clone `Client` + snapshot request; simpan `AbortHandle`.
- Tick 100 ms untuk spinner dan expiry status message.
- Redraw setiap event/tick.
- Kursor: panggil `frame.set_cursor_position(...)` hanya saat `Editing`; untuk Body gunakan posisi kursor `TextArea`. Panggil `terminal.show_cursor()` saat `Editing` dan `terminal.hide_cursor()` saat tidak.

### 9.3 Status message

- Sukses/info: hilang setelah 3 detik.
- Error: bertahan sampai aksi sukses berikutnya atau diganti error lain.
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
| `storage` | Round-trip save/load; file hilang; file korup → backup + kosong; path resolution (RP_CONFIG/XDG/HOME/fallback); tidak ada `.tmp` tersisa |
| `http` | Params berurutan + encoding spasi/`&`/unicode; URL sudah punya `?`; header default hanya saat body ada; user override `Content-Type`; baris disabled/kosong diabaikan; validasi JSON; siklus method |
| `http` | Format response: JSON pretty; non-JSON mentah; UTF-8 invalid → hex; > 1 MiB tidak di-pretty; truncation flag |
| `ui` atau `model` | Mapping warna status untuk 1xx/2xx/3xx/4xx/5xx/error |

Test tidak menambah dev-dependency. Gunakan `std::env::temp_dir()` + nama unik (PID + nanos) dan bersihkan di akhir.

### 10.3 Smoke test manual

| Skenario | Ekspektasi |
|---|---|
| `GET https://httpbin.org/get` | 200 hijau, JSON pretty |
| `POST https://httpbin.org/post` + `{"a":1}` | 200, body echo |
| `GET https://httpbin.org/status/404` | 404 kuning |
| `GET https://httpbin.org/status/500` | 500 merah |
| `GET https://httpbin.org/html` | Teks mentah, bukan error |
| `GET https://httpbin.org/delay/5`, lalu `Esc` | Dibatalkan, mode Normal |
| URL `foo` | Error tanpa network call |
| Body `{bad}` + Content-Type JSON | Diblokir dengan pesan |
| Resize ke 59×19 | Pesan terminal terlalu kecil |
| Simpan koleksi, restart `rp` | Koleksi muncul kembali |
| Rusak file JSON, restart | Backup `.corrupt-*`, daftar kosong, banner |

### 10.4 Definisi selesai

- Keempat perintah di §10.1 lulus tanpa warning.
- `target/debug/rp` ada dan bisa dijalankan.
- Semua baris smoke test berperilaku sesuai tabel.
- Tidak ada `todo!()`, `unimplemented!()`, `panic!` untuk input user, atau `unwrap()` pada data eksternal.
- Hanya satu binary yang dihasilkan: `rp`.

---

## 11. Instruksi Eksekusi

```sh
cargo new rpost --bin
cd rpost
mkdir -p src
```

1. Ganti `Cargo.toml` dengan isi §2.
2. Buat `src/model.rs`, `src/app.rs`, `src/ui.rs`, `src/http.rs`, `src/storage.rs`, dan ganti `src/main.rs` sesuai tanggung jawab §3.
3. Implementasikan seluruh perilaku §4–§9 tanpa placeholder.
4. Jalankan:

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
cargo build
cargo run
```

5. Verifikasi dengan smoke test §10.3.

---

## 12. Acceptance Criteria

- [ ] `cargo fmt --all --check` lulus.
- [ ] `cargo clippy --all-targets -- -D warnings` lulus.
- [ ] `cargo build` menghasilkan tepat satu binary `rp`.
- [ ] `cargo test` lulus, termasuk kasus storage, params, headers, dan format response.
- [ ] Semua keybinding di §7 bekerja sesuai mode/fokus, tanpa konflik.
- [ ] `Esc` saat `Loading` membatalkan request dan mengembalikan mode `Normal`.
- [ ] Timeout 30 detik terpicu pada endpoint yang menggantung.
- [ ] Response non-JSON dan binary tidak membuat aplikasi panic.
- [ ] Terminal kembali normal setelah keluar normal maupun panic.
- [ ] Koleksi bertahan setelah restart; file korup dipulihkan dengan backup.
- [ ] Layout tetap valid pada 60×20; di bawah itu menampilkan pesan.
