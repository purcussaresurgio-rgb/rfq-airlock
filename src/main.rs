use std::time::Instant;
use anyhow::{anyhow, Context, Result};
use regex::Regex;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use zeroize::Zeroize;

#[derive(Zeroize)]
#[zeroize(drop)]
struct RawDocument {
    text: String,
}

#[derive(Zeroize)]
#[zeroize(drop)]
struct ScrubbedDocument {
    sanitized_text: String,
    #[zeroize(skip)]
    token_map: HashMap<String, String>,
}

#[derive(Debug)]
struct QuoteLineItem {
    part_number: String,
    material: String,
    quantity: String,
    tolerance: String,
    due_date: String,
    notes: String,
}

#[derive(Debug)]
struct ExtractedQuote {
    buyer_reference: String,
    items: Vec<QuoteLineItem>,
}

impl RawDocument {
    fn from_pdf(path: &Path) -> Result<Self> {
        let extracted = pdf_extract::extract_text(path).unwrap_or_default();
        let trimmed = extracted.trim();
        let final_text = if trimmed.len() < 50 {
            println!("ocr: scanned pdf detected, running tesseract...");
            run_local_ocr(path)?
        } else {
            extracted
        };
        if final_text.trim().is_empty() {
            return Err(anyhow!("Could not extract any readable text from PDF."));
        }
        Ok(Self { text: final_text })
    }

    fn scrub(self, known_buyers: &[String]) -> Result<ScrubbedDocument> {
        let mut sanitized = self.text.clone();
        let mut token_map = HashMap::new();
        let mut counter = 1usize;

        for buyer in known_buyers {
            let clean = buyer.trim();
            if !clean.is_empty() && sanitized.contains(clean) {
                let token = format!("[BUYER_{}]", counter);
                counter += 1;
                sanitized = sanitized.replace(clean, &token);
                token_map.insert(token, clean.to_string());
            }
        }

        let email_re = Regex::new(r"(?i)[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}")?;
        sanitized = mask_with_regex(&sanitized, &email_re, "EMAIL", &mut token_map, &mut counter);

        let phone_re = Regex::new(r"\b(?:\+?1[-.\s]?)?\(?\d{3}\)?[-.\s]?\d{3}[-.\s]?\d{4}\b")?;
        sanitized = mask_with_regex(&sanitized, &phone_re, "PHONE", &mut token_map, &mut counter);

        let nda_re = Regex::new(r"(?im)^.*(?:confidential|proprietary|non-disclosure|nda).*$")?;
        sanitized = nda_re.replace_all(&sanitized, "[NDA_FOOTER_STRIPPED]").to_string();

        Ok(ScrubbedDocument {
            sanitized_text: sanitized,
            token_map,
        })
    }
}

fn mask_with_regex(
    input: &str,
    re: &Regex,
    prefix: &str,
    map: &mut HashMap<String, String>,
    counter: &mut usize,
) -> String {
    let mut out = input.to_string();
    let matches: Vec<String> = re.find_iter(input).map(|m| m.as_str().to_string()).collect();
    for m in matches {
        if !map.values().any(|v| v == &m) {
            let token = format!("[{}_{}]", prefix, *counter);
            *counter += 1;
            out = out.replace(&m, &token);
            map.insert(token, m);
        }
    }
    out
}

fn run_local_ocr(pdf_path: &Path) -> Result<String> {
    let tmp_prefix = "/tmp/rfq_airlock_page";
    let status = Command::new("pdftoppm")
        .args(["-png", "-r", "200"])
        .arg(pdf_path)
        .arg(tmp_prefix)
        .status()
        .context("Failed to run pdftoppm for scanned PDF. Install poppler-utils.")?;

    if !status.success() {
        return Err(anyhow!("pdftoppm failed to render scanned PDF."));
    }

    let mut combined = String::new();
    for entry in fs::read_dir("/tmp")? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("rfq_airlock_page") && name.ends_with(".png") {
            let img_path = entry.path();
            let output = Command::new("tesseract")
                .arg(&img_path)
                .arg("stdout")
                .output()
                .context("Failed to run local tesseract OCR.")?;
            combined.push_str(&String::from_utf8_lossy(&output.stdout));
            combined.push(10 as char);
            let _ = fs::remove_file(&img_path);
        }
    }
    Ok(combined)
}

impl ScrubbedDocument {
    fn extract_deterministic(&self) -> Result<ExtractedQuote> {
        let buyer_re = Regex::new(r"(?im)^Buyer:\s*(.+)$")?;
        let part_re = Regex::new(r"(?i)Part Number:\s*([^\|\n]+)")?;
        let mat_re = Regex::new(r"(?i)Material:\s*([^\|\n]+)")?;
        let qty_re = Regex::new(r"(?i)Qty:\s*([^\|\n]+)")?;
        let tol_re = Regex::new(r"(?i)Tolerance:\s*([^\|\n]+)")?;
        let due_re = Regex::new(r"(?i)Required Delivery:\s*([^\|\n]+)")?;
        let notes_re = Regex::new(r"(?i)Notes:\s*([^\|\n]+)")?;

        let mut buyer_reference = buyer_re
            .captures(&self.sanitized_text)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().split("Qty:").next().unwrap_or(m.as_str()).trim().trim_end_matches(" I").trim_end_matches(" l").trim().to_string())
            .unwrap_or_else(|| "Unknown Buyer".to_string());

        let item_split_re = Regex::new(r"(?m)^\s*\d+\.\s+")?;
        let chunks: Vec<&str> = item_split_re.split(&self.sanitized_text).skip(1).collect();

        let mut items = Vec::new();
        for chunk in chunks {
            let grab = |re: &Regex| -> String {
                re.captures(chunk)
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str().split("Qty:").next().unwrap_or(m.as_str()).trim().trim_end_matches(" I").trim_end_matches(" l").trim().to_string())
                    .unwrap_or_default()
            };

            let part_number = grab(&part_re);
            if !part_number.is_empty() {
                items.push(QuoteLineItem {
                    part_number,
                    material: grab(&mat_re),
                    quantity: grab(&qty_re),
                    tolerance: grab(&tol_re),
                    due_date: grab(&due_re),
                    notes: grab(&notes_re),
                });
            }
        }

        for (token, original) in &self.token_map {
            buyer_reference = buyer_reference.replace(token, original);
            for item in &mut items {
                item.part_number = item.part_number.replace(token, original);
                item.notes = item.notes.replace(token, original);
            }
        }

        Ok(ExtractedQuote {
            buyer_reference,
            items,
        })
    }
}

fn write_csv(quote: &ExtractedQuote, out_path: &Path) -> Result<()> {
    let mut wtr = csv::Writer::from_path(out_path)?;
    wtr.write_record([
        "Buyer",
        "Part Number",
        "Material",
        "Quantity",
        "Tolerance",
        "Due Date",
        "Notes",
    ])?;

    for item in &quote.items {
        wtr.write_record([
            &quote.buyer_reference,
            &item.part_number,
            &item.material,
            &item.quantity,
            &item.tolerance,
            &item.due_date,
            &item.notes,
        ])?;
    }
    wtr.flush()?;
    Ok(())
}


fn load_buyers() -> Vec<String> {
    fs::read_to_string("buyers.txt").unwrap_or_default().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty() && !l.starts_with(35 as char)).collect()
}

fn watch_folder() -> Result<()> {
    let (drop_d, ready_d, done_d) = (Path::new("1_Drop_RFQs_Here"), Path::new("2_Ready_CSVs"), Path::new("3_Processed_PDFs"));
    fs::create_dir_all(drop_d)?; fs::create_dir_all(ready_d)?; fs::create_dir_all(done_d)?;
    if !Path::new("buyers.txt").exists() { fs::write("buyers.txt", "Lakeshore Precision Valve Co.\n")?; }
    println!("watching ./1_Drop_RFQs_Here (ctrl+c to stop)");
    loop {
        if let Ok(entries) = fs::read_dir(drop_d) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file() && p.extension().and_then(|x| x.to_str()).map(|x| x.eq_ignore_ascii_case("pdf")).unwrap_or(false) {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    let t0 = Instant::now();
                    let stem = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
                    let csv_out = ready_d.join(format!("{}.csv", stem));
                    let rec_out = ready_d.join(format!("{}_receipt.txt", stem));
                    if let Ok(raw) = RawDocument::from_pdf(&p) {
                        if let Ok(scrubbed) = raw.scrub(&load_buyers()) {
                            let masked = scrubbed.token_map.len();
                            if let Ok(q) = scrubbed.extract_deterministic() {
                                let _ = write_csv(&q, &csv_out);
                                let secs = t0.elapsed().as_secs_f32();
                                let _ = fs::write(&rec_out, format!("file: {}.pdf\nbuyer: {}\nitems: {}\nmasked_entities: {}\nmode: offline\nelapsed: {:.2}s\n", stem, q.buyer_reference, q.items.len(), masked, secs));
                                let _ = fs::rename(&p, done_d.join(p.file_name().unwrap_or_default()));
                                println!("ok: {}.pdf -> {} ({} items, {:.2}s)", stem, csv_out.display(), q.items.len(), secs);
                            }
                        }
                    }
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}


use eframe::egui;

struct AirlockGui {
    status: String,
    last_dir: Option<std::path::PathBuf>,
}

impl Default for AirlockGui {
    fn default() -> Self {
        let _ = fs::create_dir_all("2_Ready_CSVs");
        if !Path::new("buyers.txt").exists() {
            let _ = fs::write("buyers.txt", "Lakeshore Precision Valve Co.\n");
        }
        Self {
            status: "Drop an RFQ PDF onto this window, or click Select PDF.".to_string(),
            last_dir: None,
        }
    }
}

impl AirlockGui {
    fn process_path(&mut self, pdf_path: std::path::PathBuf) {
        let t0 = Instant::now();
        let ready_d = Path::new("2_Ready_CSVs");
        let _ = fs::create_dir_all(ready_d);
        let stem = pdf_path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let csv_out = ready_d.join(format!("{}.csv", stem));
        let rec_out = ready_d.join(format!("{}_receipt.txt", stem));
        match RawDocument::from_pdf(&pdf_path).and_then(|r| r.scrub(&load_buyers())).and_then(|sc| {
            let masked = sc.token_map.len();
            sc.extract_deterministic().map(|q| (q, masked))
        }) {
            Ok((q, masked)) => {
                let _ = write_csv(&q, &csv_out);
                let secs = t0.elapsed().as_secs_f32();
                let _ = fs::write(&rec_out, format!("file: {}.pdf\nbuyer: {}\nitems: {}\nmasked_entities: {}\nmode: offline\nelapsed: {:.2}s\n", stem, q.buyer_reference, q.items.len(), masked, secs));
                self.status = format!("Done in {:.2}s: {} line items extracted ({} PII masked).\nSaved: {}", secs, q.items.len(), masked, csv_out.display());
                self.last_dir = Some(ready_d.to_path_buf());
            }
            Err(e) => {
                self.status = format!("Error: {}", e);
                self.last_dir = None;
            }
        }
    }
}

impl eframe::App for AirlockGui {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if let Some(p) = dropped.into_iter().next() {
            self.process_path(p);
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(10.0);
            ui.heading("RFQ Airlock");
            ui.label("Offline PDF-to-CSV quote extractor (zero network calls).");
            ui.add_space(14.0);
            if ui.add_sized([220.0, 38.0], egui::Button::new("Select RFQ PDF...")).clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter("PDF", &["pdf", "PDF"]).pick_file() {
                    self.process_path(p);
                }
            }
            ui.add_space(14.0);
            ui.group(|ui| {
                ui.set_min_width(400.0);
                ui.label(&self.status);
            });
            if let Some(dir) = &self.last_dir {
                ui.add_space(10.0);
                if ui.button("Open Output Folder").clicked() {
                    let _ = Command::new("xdg-open").arg(dir).spawn();
                }
            }
        });
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    if args.get(1).map(|x| x.as_str()) == Some("--watch") { return watch_folder(); }

    if args.len() < 2 {
        let opts = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([460.0, 260.0]),
            ..Default::default()
        };
        return eframe::run_native("RFQ Airlock", opts, Box::new(|_cc| Ok(Box::new(AirlockGui::default()))))
            .map_err(|e| anyhow!("GUI error: {}", e));
    }

    let pdf_path = Path::new(args.get(1).unwrap());
    let known_buyers: Vec<String> = args.iter().skip(2).cloned().collect();

    println!("reading: {}", pdf_path.display());
    let raw = RawDocument::from_pdf(pdf_path)?;

    println!("airlock: masking buyer identifiers in memory");
    let scrubbed = raw.scrub(&known_buyers)?;
    println!(
        "airlock: {} entities masked",
        scrubbed.token_map.len()
    );

    println!("parsing: extracting line items");
    let quote = scrubbed.extract_deterministic()?;

    let out_path = pdf_path.with_extension("csv");
    println!("writing: {}", out_path.display());
    write_csv(&quote, &out_path)?;

    println!("done: {} line items extracted", quote.items.len());
    Ok(())
}
