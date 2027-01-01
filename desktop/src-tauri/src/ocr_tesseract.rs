//! Recognize Text on Linux: the Tesseract program, when it is installed (it is not part of
//! Lunta), run on this computer on each page drawn as a picture in a private temporary folder,
//! in English and Swedish where it has them. Its TSV output gives each word with its box.

use super::ocr::Line;
#[cfg(target_os = "linux")]
use std::process::Command;

#[cfg(target_os = "linux")]
pub const NOT_INSTALLED: &str = "Recognize Text needs Tesseract, which reads the text of scanned pages on this computer. \
    Install it (on Ubuntu or Debian: sudo apt install tesseract-ocr; on Fedora: sudo dnf install tesseract), then try again.";

#[cfg(target_os = "linux")]
pub struct Engine {
    /// "-l eng+swe": the languages asked for that it has (none: its own default).
    languages: Option<String>,
    dir: std::path::PathBuf,
}

#[cfg(target_os = "linux")]
impl Engine {
    pub fn new() -> Result<Self, String> {
        let list = Command::new("tesseract").arg("--list-langs").output().map_err(|_| NOT_INSTALLED.to_string())?;
        // (older versions list them on standard error)
        let text = format!("{}\n{}", String::from_utf8_lossy(&list.stdout), String::from_utf8_lossy(&list.stderr));
        let dir = std::env::temp_dir().join(format!("lunta-ocr-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        Ok(Engine { languages: languages(&text), dir })
    }

    pub fn max_side(&self) -> u32 {
        8000
    }

    pub fn read(&self, img: &image::GrayImage, dpi: f64) -> Result<Vec<Line>, String> {
        let png = self.dir.join("page.png");
        img.save(&png).map_err(|e| e.to_string())?;
        let mut cmd = Command::new("tesseract");
        cmd.arg(&png).arg("stdout").arg("--dpi").arg(format!("{}", dpi.round() as u32));
        if let Some(l) = &self.languages {
            cmd.arg("-l").arg(l);
        }
        let out = cmd.arg("tsv").output().map_err(|_| NOT_INSTALLED.to_string())?;
        let _ = std::fs::remove_file(&png);
        if !out.status.success() {
            let e = String::from_utf8_lossy(&out.stderr);
            return Err(format!("Tesseract couldn't read the page: {}", e.lines().last().unwrap_or("").trim()));
        }
        Ok(lines(&String::from_utf8_lossy(&out.stdout)))
    }
}

#[cfg(target_os = "linux")]
impl Drop for Engine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// English and Swedish from `tesseract --list-langs`' list, those it has.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn languages(list: &str) -> Option<String> {
    let have: Vec<&str> = list.lines().map(str::trim).collect();
    let want: Vec<&str> = ["eng", "swe"].into_iter().filter(|l| have.contains(l)).collect();
    if want.is_empty() {
        None
    } else {
        Some(want.join("+"))
    }
}

/// The lines of Tesseract's TSV output: its words (level 5) put together by block, paragraph
/// and line, each line's box its words' together.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn lines(tsv: &str) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut key = None;
    for row in tsv.lines().skip(1) {
        let f: Vec<&str> = row.split('\t').collect();
        if f.len() < 12 || f[0] != "5" {
            continue;
        }
        let word = f[11..].join("\t");
        let word = word.trim();
        let num = |i: usize| f[i].trim().parse::<f64>().ok();
        let (Some(x), Some(y), Some(w), Some(h)) = (num(6), num(7), num(8), num(9)) else { continue };
        if word.is_empty() || w <= 0.0 || h <= 0.0 {
            continue;
        }
        let k = (f[1], f[2], f[3], f[4]);
        match out.last_mut() {
            Some(l) if key == Some(k) => {
                l.text.push(' ');
                l.text.push_str(word);
                l.x0 = l.x0.min(x);
                l.y0 = l.y0.min(y);
                l.x1 = l.x1.max(x + w);
                l.y1 = l.y1.max(y + h);
            }
            _ => {
                key = Some(k);
                out.push(Line { text: word.to_string(), x0: x, y0: y, x1: x + w, y1: y + h });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_words_make_lines() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
            1\t1\t0\t0\t0\t0\t0\t0\t2550\t3300\t-1\t\n\
            4\t1\t1\t1\t1\t0\t300\t400\t800\t60\t-1\t\n\
            5\t1\t1\t1\t1\t1\t300\t400\t350\t60\t96.1\tInledning\n\
            5\t1\t1\t1\t1\t2\t680\t405\t420\t58\t95.0\tåterkommer\n\
            5\t1\t1\t1\t2\t1\t300\t480\t200\t50\t91.0\tNästa\n\
            5\t1\t1\t1\t2\t2\t520\t480\t10\t50\t10.0\t \n\
            5\t1\t2\t1\t1\t1\t300\t700\t220\t50\t90.0\tSecond\n";
        let l = lines(tsv);
        assert_eq!(l.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), vec!["Inledning återkommer", "Nästa", "Second"]);
        assert_eq!((l[0].x0, l[0].y0, l[0].x1, l[0].y1), (300.0, 400.0, 1100.0, 463.0));
        assert!(lines("").is_empty());
    }

    #[test]
    fn languages_asked_for_that_it_has() {
        assert_eq!(languages("List of available languages in \"/usr/share/tesseract-ocr/5/tessdata/\" (3):\neng\nosd\nswe\n").as_deref(), Some("eng+swe"));
        assert_eq!(languages("List of available languages (1):\ndeu\n"), None);
    }
}
