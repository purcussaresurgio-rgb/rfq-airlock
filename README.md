# rfq-airlock

Offline, deterministic RFQ-to-CSV extractor with local PII/NDA masking in RAM.

## Usage

- **Watched folder mode:** `cargo run --release -- --watch` (drop PDFs in `1_Drop_RFQs_Here/`, collect CSVs in `2_Ready_CSVs/`)
- **Single file mode:** `cargo run --release -- quote.pdf "Buyer Name"`
