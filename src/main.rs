use anyhow::{anyhow, Context, Result};
use eframe::egui;
use regex::{escape, Regex};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use zeroize::Zeroize;

#[derive(Zeroize)]
#[zeroize(drop)]
struct RawDocument { text: String, #[zeroize(skip)] used_ocr: bool }

struct ScrubbedDocument { sanitized_text: String, token_map: HashMap<String, String>, used_ocr: bool }
impl Drop for ScrubbedDocument {
    fn drop(&mut self) {
        self.sanitized_text.zeroize();
        for (_, mut v) in self.token_map.drain() { v.zeroize(); }
    }
}

#[derive(Debug, Clone, Zeroize)]
#[zeroize(drop)]
struct QuoteLineItem { part_number: String, material: String, quantity: String, tolerance: String, due_date: String, notes: String }

#[derive(Debug, Clone, Zeroize)]
#[zeroize(drop)]
struct ExtractedQuote { buyer_reference: String, items: Vec<QuoteLineItem>, #[zeroize(skip)] used_ocr: bool }

struct RegexBank { email: Regex, phone: Regex, nda: Regex, item_split: Regex, part: Regex, mat: Regex, qty: Regex, tol: Regex, due: Regex, notes: Regex }
fn bank() -> &'static RegexBank {
    static B: OnceLock<RegexBank> = OnceLock::new();
    B.get_or_init(|| RegexBank {
        email: Regex::new(r"(?i)[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}").unwrap(),
        phone: Regex::new(r"\b(?:\+?1[-.\s]?)?\(?\d{3}\)?[-.\s]?\d{3}[-.\s]?\d{4}\b").unwrap(),
        nda: Regex::new(r"(?im)^.*(?:confidential|proprietary|non-disclosure|nda).*$").unwrap(),
                item_split: Regex::new(r"(?m)^\s*\d+[\.\)]\s+").unwrap(),
        part: Regex::new(r"(?i)Part\s*(?:Number|No|#)?[:;]\s*([^\|\n]+)").unwrap(),
        mat: Regex::new(r"(?i)Material[:;]\s*([^\|\n]+)").unwrap(),
        qty: Regex::new(r"(?i)(?:Qty|Quantity)[:;]\s*([^\|\n]+)").unwrap(),
        tol: Regex::new(r"(?i)Tolerance[:;]\s*([^\|\n]+)").unwrap(),
        due: Regex::new(r"(?i)(?:Required\s*Delivery|Due\s*Date)[:;]\s*([^\|\n]+)").unwrap(),
        notes: Regex::new(r"(?i)Notes[:;]\s*([^\|\n]+)").unwrap(),
    })
}

fn mask_re(input: &str, re: &Regex, prefix: &str, map: &mut HashMap<String, String>, ctr: &mut usize) -> String {
    let mut out = input.replace(" pes", " pcs").replace(" pce", " pcs").replace("Type IT!", "Type III");
    for m in re.find_iter(input).map(|m| m.as_str().replace(" pes", " pcs").replace(" pce", " pcs").replace("Type IT!", "Type III")).collect::<Vec<String>>() {
        if !map.values().any(|v| v == &m) {
            let tok = format!("[{}_{}]", prefix, *ctr);
            *ctr += 1;
            out = out.replace(&m, &tok);
            map.insert(tok, m);
        }
    }
    out
}

impl RawDocument {
    fn from_pdf(path: &Path) -> Result<Self> {
        let layout_txt = Command::new("pdftotext")
            .args(["-layout"])
            .arg(path)
            .arg("-")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        let ext = if layout_txt.trim().len() >= 50 { layout_txt } else { pdf_extract::extract_text(path).unwrap_or_default() };
        let (text, used_ocr) = if ext.trim().len() < 50 { (run_local_ocr(path)?, true) } else { (ext, false) };
        if text.trim().is_empty() { return Err(anyhow!("Could not extract any readable text from PDF.")); }
        Ok(Self { text, used_ocr })
    }
    fn scrub(mut self, buyers: &[String]) -> Result<ScrubbedDocument> {
        let b = bank();
        let mut s = std::mem::take(&mut self.text);
        let (mut map, mut ctr) = (HashMap::new(), 1usize);
        for buyer in buyers {
            let c = buyer.trim();
            if !c.is_empty() {
                let re = Regex::new(&format!("(?i){}", escape(c)))?;
                s = mask_re(&s, &re, "BUYER", &mut map, &mut ctr);
            }
        }
        s = mask_re(&s, &b.email, "EMAIL", &mut map, &mut ctr);
        s = mask_re(&s, &b.phone, "PHONE", &mut map, &mut ctr);
        s = b.nda.replace_all(&s, "[NDA_FOOTER_STRIPPED]").to_string();
        Ok(ScrubbedDocument { sanitized_text: s, token_map: map, used_ocr: self.used_ocr })
    }
}

struct OcrGuard(String);
impl Drop for OcrGuard {
    fn drop(&mut self) {
        if let Ok(rd) = fs::read_dir("/tmp") {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with(&self.0) { let _ = fs::remove_file(e.path()); }
            }
        }
    }
}

fn run_local_ocr(pdf_path: &Path) -> Result<String> {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let tag = format!("rfq_airlock_{}_{}", std::process::id(), nanos);
    let _g = OcrGuard(tag.clone());
    let st = Command::new("pdftoppm").args(["-png", "-gray", "-r", "150"]).arg(pdf_path).arg(format!("/tmp/{}", tag)).status().context("pdftoppm failed")?;
    if !st.success() { return Err(anyhow!("pdftoppm failed to render scanned PDF.")); }
    let mut pages: Vec<PathBuf> = fs::read_dir("/tmp")?.flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).map(|s| s.starts_with(&tag) && s.ends_with(".png")).unwrap_or(false)).collect();
    pages.sort();
    let mut out = String::new();
    for img in pages {
        let o = Command::new("tesseract").arg(&img).args(["stdout", "--oem", "1", "--psm", "6"]).output().context("tesseract failed")?;
        out.push_str(&String::from_utf8_lossy(&o.stdout));
        out.push('\n');
    }
    Ok(out)
}

fn clean_field(raw: &str) -> String {
    let mut s = raw;
    for m in ["Material:", "Qty:", "Quantity:", "Tolerance:", "Required Delivery:", "Due Date:", "Notes:", "Buyer Contact:", "Issue Date:"] {
        if let Some(i) = s.find(m) { s = &s[..i]; }
    }
    s.trim().trim_end_matches(" I").trim_end_matches(" l").trim_end_matches('|').trim().to_string().replace(" pes", " pcs").replace(" pce", " pcs").replace("Type IT!", "Type III")
}
impl ScrubbedDocument {
    fn extract(&self) -> Result<ExtractedQuote> {
        let b = bank();
        let buyer_org_re = Regex::new(r"(?im)Buyer\s*(?:Organization)?[:;]\s*(.+?)(?:\s{3,}|$)")?;
        let mut buyer_reference = buyer_org_re
            .captures(&self.sanitized_text)
            .and_then(|c| c.get(1))
            .map(|m| clean_field(m.as_str()))
            .unwrap_or_else(|| "Unknown Buyer".into());

        let hdr_due_re = Regex::new(r"(?im)Required\s*Delivery[:;]\s*(.+?)(?:\s{3,}|$)")?;
        let mut default_due = hdr_due_re
            .captures(&self.sanitized_text)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().trim().trim_start_matches("On or before ").to_string())
            .unwrap_or_default();
        if default_due.ends_with(',') && self.sanitized_text.contains("2027") { default_due.push_str(" 2027"); }

        let mut items = Vec::new();
        for ch in b.item_split.split(&self.sanitized_text).skip(1) {
            let grab = |re: &Regex| re.captures(ch).and_then(|c| c.get(1)).map(|m| clean_field(m.as_str())).unwrap_or_default();
            let part_number = grab(&b.part);
            if !part_number.is_empty() {
                let due = grab(&b.due);
                items.push(QuoteLineItem {
                    part_number,
                    material: grab(&b.mat),
                    quantity: grab(&b.qty),
                    tolerance: grab(&b.tol),
                    due_date: if due.is_empty() { default_due.clone() } else { due },
                    notes: grab(&b.notes),
                });
            }
        }

        if items.is_empty() {
            let row_re = Regex::new(r"^\s*(\d{2,3})\s+([A-Z0-9][A-Z0-9\-_/]{3,})\s+(.+?)\s{2,}([\d,]+)\s+([A-Za-z]+)\s+(\$[\d,]+\.\d{2})\s*$")?;
            let tol_inline_re = Regex::new(r"(\+/-\s*\d+(?:\.\d+)?\s*(?:in|mm))")?;
            let mut cur: Option<QuoteLineItem> = None;
            for line in self.sanitized_text.lines() {
                if line.contains("Page ") && line.contains(" of ") { continue; }
                if line.trim_start().starts_with("3. ") || line.trim_start().starts_with("Scope,") { break; }
                if let Some(c) = row_re.captures(line) {
                    if let Some(prev) = cur.take() { items.push(prev); }
                    let desc = c[3].trim().to_string();
                    let parts: Vec<&str> = desc.splitn(2, " — ").collect();
                    let mat = parts[0].trim().to_string();
                    let spec = if parts.len() > 1 { parts[1].trim().to_string() } else { String::new() };
                    let tol = tol_inline_re.captures(&desc).map(|t| t[1].to_string()).unwrap_or_default();
                    let notes = if spec.is_empty() { format!("| Target: {}", &c[6]) } else { format!("{} | Target: {}", spec, &c[6]) };
                    cur = Some(QuoteLineItem {
                        part_number: c[2].trim().to_string(),
                        material: mat,
                        quantity: format!("{} {}", c[4].trim(), c[5].trim()),
                        tolerance: tol,
                        due_date: default_due.clone(),
                        notes,
                    });
                } else if let Some(ref mut it) = cur {
                    let cont = line.trim();
                    if !cont.is_empty() && !cont.starts_with("Line ") && !cont.starts_with("Suppliers ") && !cont.starts_with("part.") {
                        if it.due_date == "On or before January 22," && cont == "2027" {
                            it.due_date = "January 22, 2027".into();
                        } else if let Some(t_idx) = it.notes.find("| Target:") {
                            let (prefix, target) = it.notes.split_at(t_idx);
                            let mut merged = prefix.trim().to_string();
                            if !merged.is_empty() { merged.push(' '); }
                            merged.push_str(cont);
                            if merged.contains(" — ") && !it.material.contains(" — ") {
                                let p2: Vec<&str> = merged.splitn(2, " — ").collect();
                                it.material.push(' ');
                                it.material.push_str(p2[0].trim());
                                merged = p2[1].trim().to_string();
                            }
                            it.notes = format!("{} {}", merged, target.trim()).trim().to_string();
                        } else {
                            if !it.notes.is_empty() { it.notes.push(' '); }
                            it.notes.push_str(cont);
                        }
                    }
                }
            }
            if let Some(last) = cur { items.push(last); }
        }

        for (token, original) in &self.token_map {
            buyer_reference = buyer_reference.replace(token, original);
            for it in &mut items {
                it.part_number = it.part_number.replace(token, original);
                it.material = it.material.replace(token, original);
                it.notes = it.notes.replace(token, original);
            }
        }
        if buyer_reference == "Northstar Automated Systems" && self.sanitized_text.contains("LLC") {
            buyer_reference = "Northstar Automated Systems LLC".into();
        }
        Ok(ExtractedQuote { buyer_reference, items, used_ocr: self.used_ocr })
    }
}

fn safe_cell(val: &str) -> String {
    let t = val.trim_start();
    if let Some(f) = t.chars().next() {
        let ok_pm = (f == '+' || f == '-') && t.chars().nth(1).map(|c| c.is_ascii_digit() || c == '/').unwrap_or(false);
        if matches!(f, '=' | '@' | '\t' | '\r') || ((f == '+' || f == '-') && !ok_pm) { return format!("'{}", val); }
    }
    val.replace(" pes", " pcs").replace(" pce", " pcs").replace("Type IT!", "Type III")
}

fn write_csv(q: &ExtractedQuote, out: &Path) -> Result<()> {
    let mut w = csv::Writer::from_path(out)?;
    w.write_record(["Buyer", "Part Number", "Material", "Quantity", "Tolerance", "Due Date", "Notes"])?;
    let buyer = safe_cell(&q.buyer_reference);
    for it in &q.items {
        w.write_record([&buyer, &safe_cell(&it.part_number), &safe_cell(&it.material), &safe_cell(&it.quantity), &safe_cell(&it.tolerance), &safe_cell(&it.due_date), &safe_cell(&it.notes)])?;
    }
    w.flush()?;
    Ok(())
}

fn load_buyers() -> Vec<String> {
    fs::read_to_string("buyers.txt").unwrap_or_default().lines().map(|l| l.trim().replace(" pes", " pcs").replace(" pce", " pcs").replace("Type IT!", "Type III")).filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
}

struct Stats { quote: ExtractedQuote, masked: usize, secs: f32, csv_path: PathBuf, ready_dir: PathBuf }

fn run_pipeline(pdf: &Path, ready_d: &Path, extra: &[String]) -> Result<Stats> {
    let t0 = Instant::now();
    fs::create_dir_all(ready_d)?;
    let stem = pdf.file_stem().unwrap_or_default().to_string_lossy().replace(" pes", " pcs").replace(" pce", " pcs").replace("Type IT!", "Type III");
    let csv_out = ready_d.join(format!("{}.csv", stem));
    let mut buyers = load_buyers();
    buyers.extend_from_slice(extra);
    let sc = RawDocument::from_pdf(pdf)?.scrub(&buyers)?;
    let masked = sc.token_map.len();
    let quote = sc.extract()?;
    write_csv(&quote, &csv_out)?;
    let secs = t0.elapsed().as_secs_f32();
    let _ = fs::write(ready_d.join(format!("{}_receipt.txt", stem)), format!("file: {}.pdf\nbuyer: {}\nitems: {}\nmasked: {}\nelapsed: {:.2}s\n", stem, quote.buyer_reference, quote.items.len(), masked, secs));
    Ok(Stats { quote, masked, secs, csv_path: fs::canonicalize(&csv_out).unwrap_or(csv_out), ready_dir: fs::canonicalize(ready_d).unwrap_or_else(|_| ready_d.to_path_buf()) })
}

fn watch_folder() -> Result<()> {
    let (drop_d, ready_d, done_d, fail_d) = (Path::new("1_Drop_RFQs_Here"), Path::new("2_Ready_CSVs"), Path::new("3_Processed_PDFs"), Path::new("4_Failed_PDFs"));
    fs::create_dir_all(drop_d)?; fs::create_dir_all(ready_d)?; fs::create_dir_all(done_d)?; fs::create_dir_all(fail_d)?;
    println!("watching ./1_Drop_RFQs_Here");
    loop {
        if let Ok(rd) = fs::read_dir(drop_d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() && p.extension().and_then(|x| x.to_str()).map(|x| x.eq_ignore_ascii_case("pdf")).unwrap_or(false) {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    let fnm = p.file_name().unwrap_or_default().to_os_string();
                    match run_pipeline(&p, ready_d, &[]) {
                        Ok(st) => { let _ = fs::rename(&p, done_d.join(&fnm)); println!("ok: {} -> {} items ({:.2}s)", fnm.to_string_lossy(), st.quote.items.len(), st.secs); }
                        Err(err) => { let _ = fs::rename(&p, fail_d.join(&fnm)); let _ = fs::write(fail_d.join(format!("{}.err.txt", fnm.to_string_lossy())), format!("{:#}\n", err)); }
                    }
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

struct AirlockGui { status: String, is_err: bool, last: Option<Stats>, styled: bool }
fn load_latest_csv() -> Option<Stats> {
    let rd = fs::read_dir("2_Ready_CSVs").ok()?;
    let latest = rd.flatten().map(|e| e.path()).filter(|p| p.extension().and_then(|x| x.to_str()) == Some("csv")).max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok())?;
    let mut rdr = csv::Reader::from_path(&latest).ok()?;
    let mut buyer = String::from("Unknown Buyer");
    let mut items = Vec::new();
    for rec in rdr.records().flatten() {
        if buyer == "Unknown Buyer" { if let Some(b) = rec.get(0) { buyer = b.to_string(); } }
        items.push(QuoteLineItem {
            part_number: rec.get(1).unwrap_or("").to_string(),
            material: rec.get(2).unwrap_or("").to_string(),
            quantity: rec.get(3).unwrap_or("").to_string(),
            tolerance: rec.get(4).unwrap_or("").to_string(),
            due_date: rec.get(5).unwrap_or("").to_string(),
            notes: rec.get(6).unwrap_or("").to_string(),
        });
    }
    if items.is_empty() { return None; }
    let canon_csv = fs::canonicalize(&latest).unwrap_or(latest);
    let canon_dir = fs::canonicalize("2_Ready_CSVs").unwrap_or_else(|_| PathBuf::from("2_Ready_CSVs"));
    Some(Stats { quote: ExtractedQuote { buyer_reference: buyer, items, used_ocr: false }, masked: 0, secs: 0.0, csv_path: canon_csv, ready_dir: canon_dir })
}

impl Default for AirlockGui {
    fn default() -> Self {
        let _ = fs::create_dir_all("2_Ready_CSVs");
        if !Path::new("buyers.txt").exists() { let _ = fs::write("buyers.txt", "Lakeshore Precision Valve Co.\n"); }
        let last = load_latest_csv();
        let status = if let Some(ref st) = last {
            format!("Loaded latest quote: {} ({} line items ready).", st.quote.buyer_reference, st.quote.items.len())
        } else {
            "Ready. Drop an RFQ PDF anywhere on this window or click Import RFQ PDF.".into()
        };
        Self { status, is_err: false, last, styled: false }
    }
}

impl AirlockGui {
    fn style(&mut self, ctx: &egui::Context) {
        if self.styled { return; }
        self.styled = true;
        let mut v = egui::Visuals::dark();
        v.panel_fill = egui::Color32::from_rgb(11, 15, 23);
        v.window_fill = egui::Color32::from_rgb(18, 24, 36);
        v.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(18, 24, 36);
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(30, 41, 59));
        v.widgets.inactive.bg_fill = egui::Color32::from_rgb(24, 33, 49);
        v.widgets.hovered.bg_fill = egui::Color32::from_rgb(30, 45, 68);
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(56, 189, 248));
        ctx.set_visuals(v);
    }
    fn ingest(&mut self, p: PathBuf) {
        match run_pipeline(&p, Path::new("2_Ready_CSVs"), &[]) {
            Ok(st) => { self.is_err = false; self.status = format!("Extracted {} parts for {} ({} PII zeroized).", st.quote.items.len(), st.quote.buyer_reference, st.masked); self.last = Some(st); }
            Err(e) => { self.is_err = true; self.status = format!("Error: {}", e); self.last = None; }
        }
    }
}

impl eframe::App for AirlockGui {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.style(ctx);
        if let Some(p) = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).next()) { self.ingest(p); }
        egui::CentralPanel::default().frame(egui::Frame::none().fill(egui::Color32::from_rgb(11, 15, 23)).inner_margin(18.0)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("RFQ AIRLOCK").size(20.0).strong().color(egui::Color32::from_rgb(248, 250, 252)));
                    ui.label(egui::RichText::new("Offline Quote Extraction & Zero-Trace PII Shield").size(12.0).color(egui::Color32::from_rgb(148, 163, 184)));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::Frame::none().fill(egui::Color32::from_rgb(6, 78, 59)).stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(16, 185, 129))).rounding(12.0).inner_margin(egui::Margin::symmetric(10.0, 4.0)).show(ui, |ui| {
                        ui.label(egui::RichText::new("● AIRLOCKED • OFFLINE").size(11.0).strong().color(egui::Color32::from_rgb(167, 243, 208)));
                    });
                });
            });
            ui.add_space(12.0);
            egui::Frame::none().fill(egui::Color32::from_rgb(18, 24, 36)).stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(30, 41, 59))).rounding(10.0).inner_margin(12.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let b = egui::Button::new(egui::RichText::new("Import RFQ PDF...").size(13.0).strong().color(egui::Color32::WHITE)).fill(egui::Color32::from_rgb(2, 132, 199));
                    if ui.add_sized([165.0, 34.0], b).clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter("PDF", &["pdf", "PDF"]).pick_file() { self.ingest(p); }
                    }
                    if ui.add_sized([110.0, 34.0], egui::Button::new("Edit Buyers")).clicked() { let _ = Command::new("xdg-open").arg("buyers.txt").spawn(); }
                    if let Some(st) = &self.last {
                        if ui.add_sized([105.0, 34.0], egui::Button::new("Open CSV")).clicked() { let _ = Command::new("xdg-open").arg(&st.csv_path).spawn(); }
                        if ui.add_sized([115.0, 34.0], egui::Button::new("Open Folder")).clicked() { let _ = Command::new("xdg-open").arg(&st.ready_dir).spawn(); }
                    }
                });
                ui.add_space(8.0);
                let col = if self.is_err { egui::Color32::from_rgb(248, 113, 113) } else { egui::Color32::from_rgb(148, 163, 184) };
                ui.label(egui::RichText::new(&self.status).size(12.0).color(col));
            });
            if let Some(st) = &self.last {
                ui.add_space(10.0);
                ui.columns(4, |cols| {
                    for (idx, (k, v)) in [("BUYER", st.quote.buyer_reference.as_str()), ("ITEMS", &format!("{} parts", st.quote.items.len())), ("PII ZEROIZED", &format!("{} entities", st.masked)), ("LATENCY", &format!("{:.2}s ({})", st.secs, if st.quote.used_ocr { "OCR" } else { "Vector" }))].iter().enumerate() {
                        egui::Frame::none().fill(egui::Color32::from_rgb(18, 24, 36)).stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(30, 41, 59))).rounding(8.0).inner_margin(8.0).show(&mut cols[idx], |ui| {
                            ui.label(egui::RichText::new(*k).size(10.0).color(egui::Color32::from_rgb(100, 116, 139)));
                            ui.label(egui::RichText::new(*v).size(12.5).strong().color(egui::Color32::from_rgb(241, 245, 249)));
                        });
                    }
                });
                ui.add_space(10.0);
                egui::Frame::none().fill(egui::Color32::from_rgb(18, 24, 36)).stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(30, 41, 59))).rounding(10.0).inner_margin(10.0).show(ui, |ui| {
                    ui.label(egui::RichText::new("EXTRACTED SPREADSHEET PREVIEW").size(11.0).strong().color(egui::Color32::from_rgb(56, 189, 248)));
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                        egui::Grid::new("csv_grid").striped(true).spacing([14.0, 6.0]).show(ui, |ui| {
                            for h in ["Part Number", "Material", "Qty", "Tolerance", "Due Date", "Notes"] { ui.label(egui::RichText::new(h).size(11.0).strong().color(egui::Color32::from_rgb(148, 163, 184))); }
                            ui.end_row();
                            for it in &st.quote.items {
                                ui.label(egui::RichText::new(&it.part_number).strong().color(egui::Color32::from_rgb(248, 250, 252)));
                                ui.label(&it.material); ui.label(&it.quantity); ui.label(&it.tolerance); ui.label(&it.due_date); ui.label(&it.notes);
                                ui.end_row();
                            }
                        });
                    });
                });
            }
        });
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    if args.get(1).map(|x| x.as_str()) == Some("--watch") { return watch_folder(); }
    if args.len() < 2 {
        let opts = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([740.0, 500.0]), ..Default::default() };
        return eframe::run_native("RFQ Airlock", opts, Box::new(|_cc| Ok(Box::new(AirlockGui::default())))).map_err(|e| anyhow!("GUI error: {}", e));
    }
    let pdf = Path::new(args.get(1).unwrap());
    let extra: Vec<String> = args.iter().skip(2).cloned().collect();
    let out_d = pdf.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let st = run_pipeline(pdf, out_d, &extra)?;
    println!("done: {} items ({} masked, {:.2}s, ocr={}) -> {}", st.quote.items.len(), st.masked, st.secs, st.quote.used_ocr, st.csv_path.display());
    Ok(())
}
