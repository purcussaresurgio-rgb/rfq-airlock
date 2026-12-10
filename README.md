# RFQ Airlock

**100% Offline, Zero-Telemetry PDF-to-CSV Quote Extractor & PII Redaction Engine for Manufacturing, Aerospace, and Industrial Suppliers.**

![Rust](https://shields.io)
![Network](https://shields.io)
![Memory](https://shields.io)

`rfq-airlock` converts incoming customer Request for Quote (RFQ) PDFs—including multi-column industrial schedules and scanned paper documents—into clean, ERP-ready CSV spreadsheets in fractions of a second, with **zero cloud uploads, zero API keys, and zero subscriptions**.

---

## Plain-English Overview: What It Is & Who Uses It

### Who Wants This
* **Machine Shops & Contract Manufacturers:** Quoting teams that receive dozens of RFQ PDFs every week and lose hours manually re-typing part numbers, alloys, tolerances, quantities, and delivery dates into Excel, JobBOSS, E2, or Global Shop.
* **Aerospace, Defense & Medical Suppliers (ITAR / EAR / NDA-Bound):** Shops prohibited from uploading customer drawings, buyer identities, or proprietary bills of materials into cloud AI tools or web converters.
* **Operations & IT Leaders:** Teams needing a standalone local desktop app with zero background cloud agents, zero open ports, and zero vendor lock-in.

### What Problem It Solves
1. **Eliminates Manual Data Entry:** Turns multi-line RFQ tables and scanned PDFs into structured spreadsheets ready for immediate pricing and ERP import.
2. **Protects Customer Confidentiality:** Masks buyer names (`buyers.txt`), emails, phone numbers, and NDA footers in RAM during parsing—then overwrites those secrets (`zeroize`) as soon as your CSV is saved.
3. **Blocks Spreadsheet Formula Traps:** Neutralizes malicious formulas (`=`, `@`, non-numeric `+`/`-`) hidden inside PDF notes before Excel opens the file.

### How to Use It
1. **Desktop App (`rfq-airlock`):** Drag and drop any PDF onto the dark Obsidian & Slate dashboard (or click **Import RFQ PDF...**), review the live table preview, and click **Open CSV**.
2. **Watched Folder (`rfq-airlock --watch`):** Drop PDFs into `1_Drop_RFQs_Here/`. Clean CSVs and receipts output to `2_Ready_CSVs/`, originals move to `3_Processed_PDFs/`, and failed files quarantine to `4_Failed_PDFs/`.
3. **CLI Mode:** Run `rfq-airlock quote.pdf "Buyer Name"` to extract a CSV beside the source PDF.

---

## Verified Benchmark & Test Results (December 10, 2026)

Tested on low-power Linux hardware (ASUS Celeron Chromebook / Crostini Debian) with **zero compiler warnings**:

| Test Case | Document Type | Items Extracted | PII Zeroized | Latency | Outcome |
| :--- | :--- | :---: | :---: | :---: | :--- |
| **`RFQ-2026-0894-IND` (Northstar Automated Systems LLC)** | Multi-column procurement schedule + wrapped specs & target prices | **6 / 6** | **1** (`Buyer Organization`) | **0.24s** (`vector`) | **100% accuracy** across SKUs, alloys, quantities, wrapped delivery dates (`January 22, 2027`), and target prices |
| **`sim_rfq_2026.pdf` (Lakeshore Precision Valve Co.)** | Scanned rasterized PDF + injected `=SUM(A1:A2)` payload + OCR noise | **3 / 3** | **2** (`Buyer` + contact PII) | **3.14s** (`grayscale OCR`) | **100% accuracy**; OCR `pes` -> `pcs` normalized; formula neutralized to `'=SUM(A1:A2)...` |

---

## Technical Architecture Review (Systems & Security Engineering)

* **Memory-Zeroized PII Airlock (`zeroize`):** `RawDocument`, `ScrubbedDocument` (including every key/value in `token_map`), `QuoteLineItem`, and `ExtractedQuote` implement deterministic `Zeroize` / `Drop` scrubbers so secrets are wiped from heap memory immediately after extraction.
* **Zero-Allocation Static Regex Bank (`OnceLock`):** Compiles all extraction and redaction patterns once per process.
* **Dual-Pipeline Ingestion (`pdftotext -layout` + Grayscale Tesseract OCR):** Preserves column geometry on vector PDFs (`0.24s`) and falls back to 150-DPI grayscale rasterization + LSTM OCR (`--oem 1 --psm 6`) with PID/nanosecond-scoped `/tmp` RAII cleanup (`OcrGuard`).
* **Dual-Format Parser & CSV Injection Guard:** Parses both numbered key-value RFQ blocks and multi-line tabular schedules while neutralizing spreadsheet DDE/formula triggers (`=`, `@`, `\t`, `\r`, non-numeric `+`/`-`) and preserving `+/-` engineering tolerances.
* **Native Immediate-Mode GUI (`eframe` / `egui 0.29`):** Obsidian & Slate theme (`#0B0F17` / `#121824`) with drag-and-drop ingestion, KPI telemetry cards, auto-loading of the latest CSV on launch, and an inline spreadsheet preview grid.

## Quick Start
```bash
sudo apt-get update && sudo apt-get install -y poppler-utils tesseract-ocr
git clone git@github.com:purcussaresurgio-rgb/rfq-airlock.git && cd rfq-airlock
cargo build --release && ./target/release/rfq-airlock
```
 with PID/nanosecond-scoped `/tmp` RAII cleanup (`OcrGuard`).
* **Dual-Format Parser & CSV Injection Guard:** Parses both numbered key-value RFQ blocks and multi-line tabular schedules while neutralizing spreadsheet DDE/formula triggers (`=`, `@`, `\t`, `\r`, non-numeric `+`/`-`) and preserving `+/-` tolerances.
* **Native Immediate-Mode GUI (`eframe` / `egui 0.29`):** Obsidian & Slate theme (`#0B0F17` / `#121824`) with drag-and-drop ingestion, KPI telemetry cards, auto-loading of the latest CSV on launch, and an inline spreadsheet preview grid.

## Quick Start
```bash
sudo apt-get update && sudo apt-get install -y poppler-utils tesseract-ocr
git clone git@github.com:purcussaresurgio-rgb/rfq-airlock.git && cd rfq-airlock
cargo build --release && ./target/release/rfq-airlock
```
