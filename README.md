# rfq-airlock

Offline RFQ-to-CSV quote extractor for machine shops, fabricators, and suppliers.

`rfq-airlock` reads incoming Request for Quote (RFQ) PDFs—including scanned paper documents—and extracts part numbers, materials, quantities, tolerances, due dates, and notes into a CSV ready for Excel or ERP import.

Everything runs 100% locally on the workstation with zero network calls, zero cloud APIs, and zero subscriptions.

## Who This Is For
- Estimators and quoting teams reducing manual copy-paste entry from repeat customer PDFs into Excel, JobBOSS, E2, or Global Shop.
- NDA and compliance-sensitive shops: buyer names (`buyers.txt`), emails, phone numbers, and confidentiality footers are masked in RAM using `zeroize` during extraction and restored locally in the output CSV.
- IT and operations managers needing a standalone binary with no background services, no open network ports, and local offline OCR (`pdftoppm` + `tesseract`).

## How to Use It

### 1. Desktop Window Mode
Run with no arguments (or double-click the executable):
`cargo run --release`
Click **Select RFQ PDF...** or drag and drop a PDF onto the window. The `.csv` and a plain-text `_receipt.txt` log appear in `2_Ready_CSVs/`.

### 2. Watched Folder Mode
Run with `--watch` to monitor `1_Drop_RFQs_Here/` automatically:
`cargo run --release -- --watch`
Drop any PDF into `1_Drop_RFQs_Here/`. Extracted spreadsheets go to `2_Ready_CSVs/` and originals move to `3_Processed_PDFs/`.

### 3. Single-File CLI Mode
Process one PDF directly from the terminal:
`cargo run --release -- path/to/quote.pdf "Buyer Company Name"`

## Customizing Buyer Masking
Add one customer name per line in `buyers.txt`. Those names are masked in RAM during processing and restored in the final CSV.
