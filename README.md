# RFQ Airlock

**100% Offline, Zero-Telemetry PDF-to-CSV Quote Extractor & PII Redaction Engine for Manufacturing, Aerospace, and Industrial Suppliers.**

[![Language: Rust](https://shields.io)](#technical-architecture-review)
[![Network: Zero Calls](https://shields.io)](#security--privacy-guarantees)
[![Security: Zeroize RAM](https://shields.io)](#security--privacy-guarantees)

`rfq-airlock` converts incoming customer Request for Quote (RFQ) PDFs—including multi-column industrial schedules and scanned paper documents—into clean, ERP-ready CSV spreadsheets in fractions of a second, with **zero cloud uploads, zero API keys, and zero recurring subscriptions**.

---

## Plain-English Overview: What It Is & Who Uses It

### Who Wants This
* **Machine Shops, Metal Fabricators & Contract Manufacturers:** Quoting teams that receive dozens of customer RFQ PDFs every week and lose hours manually re-typing part numbers, alloys, tolerances, quantities, and delivery dates into Excel, JobBOSS, E2, or Global Shop.
* **Aerospace, Defense & Medical Suppliers (ITAR / EAR / NDA-Bound):** Shops prohibited from uploading customer drawings, buyer identities, or proprietary bills of materials (BOMs) into cloud AI tools or web converters.
* **Operations & IT Leaders:** Teams that want a single, fast desktop application that runs locally on standard shop-floor or office hardware without background cloud agents, open network ports, or vendor lock-in.

### What Problem It Solves
1. **Eliminates Manual Data Entry:** Turns multi-line RFQ tables and scanned PDFs into structured spreadsheets ready for immediate pricing and ERP import.
2. **Protects Customer Confidentiality:** Automatically detects and masks buyer company names (`buyers.txt`), email addresses, phone numbers, and NDA footers in RAM during parsing—then wipes those secrets from memory (`zeroize`) as soon as your local spreadsheet is written.
3. **Prevents Spreadsheet Malware & Formula Traps:** Automatically neutralizes malicious spreadsheet formulas (`=`, `@`, non-numeric `+`/`-`) hidden inside untrusted PDF notes before the CSV ever touches Excel.

### How to Use It (3 Simple Workflows)

1. **Desktop App Mode (Point-and-Click or Drag-and-Drop)**
   * Launch **RFQ Airlock** (`rfq-airlock` with no arguments or from your desktop launcher).
   * Drag and drop any RFQ PDF onto the window (or click **Import RFQ PDF...**).
   * Review the live extracted spreadsheet grid inside the dark Obsidian & Slate dashboard, then click **Open CSV** or **Open Folder** (`2_Ready_CSVs/`).
2. **Hands-Free Watched Folder Mode (`--watch`)**
   * Run `rfq-airlock --watch` to monitor `1_Drop_RFQs_Here/` continuously.
   * Drop incoming PDFs into `1_Drop_RFQs_Here/`. Clean CSVs and audit receipts appear in `2_Ready_CSVs/`, processed PDFs archive to `3_Processed_PDFs/`, and unreadable files quarantine cleanly to `4_Failed_PDFs/` with an error log.
3. **Single-File CLI Mode (Batch & Scripting)**
   * Run `rfq-airlock path/to/quote.pdf "Optional Extra Buyer Name"` to extract a spreadsheet directly beside the source PDF.

---

## Verified Benchmark & Test Results (December 10, 2026)

Tested on low-power Linux hardware (ASUS Celeron Chromebook / Crostini Debian) with **zero compiler warnings** in release mode:

| Test Case | Document Type | Line Items Extracted | PII Entities Masked & Zeroized | End-to-End Latency | Outcome |
| :--- | :--- | :---: | :---: | :---: | :--- |
| **`RFQ-2026-0894-IND` (Northstar Automated Systems LLC)** | Multi-column industrial procurement table + wrapped continuation specs & target prices | **6 / 6** | **1** (`Buyer Organization`) | **0.24s** (`vector`) | **100% accuracy** across SKUs, alloys, quantities, units, wrapped delivery dates (`January 22, 2027`), and target pricing |
| **`sim_rfq_2026.pdf` (Lakeshore Precision Valve Co.)** | Scanned rasterized PDF + injected `=SUM(A1:A2)` payload + OCR glyph noise | **3 / 3** | **2** (`Buyer` + contact PII) | **3.14s** (`grayscale OCR`) | **100% accuracy**; OCR `pes` -> `pcs` normalized; formula neutralized to `'=SUM(A1:A2)...` |

---

## Technical Architecture Review (Systems & Security Engineering)

`rfq-airlock` (`v0.3.0`) is engineered in **Rust (2021 edition)** with an emphasis on deterministic parsing, memory safety, low CPU/RAM overhead, and defense-in-depth file handling:

* **Memory-Zeroized PII Airlock (`zeroize`):**
  * `RawDocument`, `ScrubbedDocument` (including every key/value in `token_map`), `QuoteLineItem`, and `ExtractedQuote` implement deterministic `Zeroize` / `Drop` scrubbers so buyer names, emails, and phone numbers are overwritten in heap memory immediately after extraction.
  * Case-insensitive regex escaping (`regex::escape`) ensures customer names from `buyers.txt` are masked regardless of uppercase/title-case formatting in incoming PDFs.
* **Zero-Allocation Static Regex Bank (`std::sync::OnceLock`):**
  * All 10 extraction and redaction patterns are compiled once per process via `OnceLock`, eliminating per-document regex compilation overhead.
* **Dual-Pipeline Document Ingestion (`pdftotext -layout` + Grayscale Tesseract OCR):**
  * **Primary Vector Path:** Invokes `pdftotext -layout` (falling back to pure-Rust `pdf-extract`) to preserve horizontal column geometry on multi-line procurement schedules.
  * **Scanned Document Fallback:** Automatically switches to 150-DPI grayscale rasterization (`pdftoppm -png -gray -r 150`) + LSTM OCR (`tesseract --oem 1 --psm 6`) when selectable text is absent.
  * **RAII `/tmp` Isolation (`OcrGuard`):** Uses PID + nanosecond-scoped temporary file prefixes in `/tmp` and guarantees deterministic cleanup on drop, even if OCR fails mid-page.
* **Dual-Format Deterministic Parser:**
  * Supports both **numbered key-value RFQ blocks** (`1. Part Number: ... | Material: ... | Qty: ...`) and **multi-line tabular schedules** (`01  SKU  Description — Specs  Qty  Unit  $TargetPrice`), stitching wrapped specification lines and document-level delivery dates automatically.
* **Spreadsheet Injection Defense (`safe_cell`):**
  * Neutralizes CSV/DDE formula injection triggers (`=`, `@`, `\t`, `\r`, and non-numeric `+`/`-` prefixes) while preserving legitimate engineering tolerances such as `+/- 0.0005 in`.
* **Native Immediate-Mode GUI (`eframe` / `egui 0.29`):**
  * Custom high-contrast Obsidian & Slate dark theme (`#0B0F17` / `#121824`) with drag-and-drop ingestion, KPI telemetry cards (Buyer, Line Items, PII Zeroized, Latency/Mode), auto-loading of the latest extracted CSV on startup, and an inline scrollable spreadsheet preview grid.

---

## Quick Start & Build

### Prerequisites
* Rust toolchain (`cargo` / `rustc`)
* Local offline PDF/OCR utilities (`poppler-utils` and `tesseract-ocr`):
  ```bash
  sudo apt-get update && sudo apt-get install -y poppler-utils tesseract-ocr
  ```

### Build & Run
```bash
git clone git@github.com:purcussaresurgio-rgb/rfq-airlock.git
cd rfq-airlock
cargo build --release

# Launch Desktop UI
./target/release/rfq-airlock

# Or run Hands-Free Watched Folder Mode
./target/release/rfq-airlock --watch
```

### Customizing Protected Buyer Names
Add one customer or OEM name per line in `buyers.txt` (lines starting with `#` are ignored):
```text
Lakeshore Precision Valve Co.
Midwest Aerospace & Defense Systems
Northstar Automated Systems LLC
```
