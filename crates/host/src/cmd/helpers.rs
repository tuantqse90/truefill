//! A bot's code is its own file and the files of its folder it imports. Everything that asks "is this still the same
//! code" asks here: a saved test keeps its place in the list only while all of it is the same.

use std::path::{Path, PathBuf};

use crate::ctx::write_atomic;

/// The code of a bot as it was read at one moment.
#[derive(Clone, Default, PartialEq)]
pub struct Code {
    pub own: Vec<u8>,
    /// The helper files it imports, and the ones those import: the name inside the folder and the text, by name.
    pub beside: Vec<(String, Vec<u8>)>,
}

/// A package (a folder) counts with all of its files, up to this many.
const MOST: usize = 200;

impl Code {
    pub fn read(path: &Path) -> Code {
        let own = std::fs::read(path).unwrap_or_default();
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let me = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let mut beside: Vec<(String, Vec<u8>)> = Vec::new();
        let mut ask = asked(&own);
        while let Some(name) = ask.pop() {
            let mut found = vec![PathBuf::from(format!("{name}.py"))];
            package(&dir, Path::new(&name), &mut found);
            for rel in found {
                let Some(k) = rel.to_str().map(|k| k.replace('\\', "/")) else { continue };
                if k == me || beside.len() >= MOST || beside.iter().any(|b| b.0 == k) { continue; }
                let Ok(text) = std::fs::read(dir.join(&rel)) else { continue };
                ask.extend(asked(&text));
                beside.push((k, text));
            }
        }
        beside.sort();
        Code { own, beside }
    }

    /// The same files in another folder: what a run that began with this code goes on with after the person changed it.
    pub fn write(&self, dir: &Path, file: &str) -> std::io::Result<PathBuf> {
        for (name, text) in &self.beside {
            let p = dir.join(name);
            if let Some(d) = p.parent() { std::fs::create_dir_all(d)?; }
            std::fs::write(p, text)?;
        }
        std::fs::create_dir_all(dir)?;
        let p = dir.join(file);
        std::fs::write(&p, &self.own)?;
        Ok(p)
    }
}

/// The code a bot on paper was started with, kept as `<id>.py`. One that imports helper files has all of it once more in
/// a folder of its own, `<id>/`, and runs from there: two bots may have been started with two versions of one file.
pub fn keep(code: &Code, file: &Path) -> std::io::Result<()> {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("bot.py");
    if !code.beside.is_empty() { code.write(&file.with_extension(""), name)?; }
    write_atomic(file, &code.own)
}
/// The file to run of what [`keep`] kept.
pub fn kept(file: &Path) -> PathBuf {
    let own = file.file_name().map(|n| file.with_extension("").join(n)).unwrap_or_default();
    if own.exists() { own } else { file.to_path_buf() }
}
pub fn forget(file: &Path) {
    let _ = std::fs::remove_file(file);
    let _ = std::fs::remove_dir_all(file.with_extension(""));
}

/// A bot's code for the length of one test: the person may go on writing while a long one runs, and all of its runs are
/// of the code it began with.
pub struct Frozen {
    pub code: Code,
    path: PathBuf,
    /// Where a copy goes once it is needed; it is gone with this.
    spare: PathBuf,
    copy: Option<PathBuf>,
}

impl Frozen {
    pub fn new(path: &str, spare: PathBuf) -> Frozen { Frozen { code: Code::read(Path::new(path)), path: PathBuf::from(path), spare, copy: None } }
    /// The copy to run, from the moment the bot's file or one it imports is not what it was; none while nothing changed.
    pub fn copy(&mut self) -> std::io::Result<Option<String>> {
        if self.copy.is_none() && Code::read(&self.path) != self.code {
            let name = self.path.file_name().and_then(|n| n.to_str()).unwrap_or("bot.py").to_string();
            self.copy = Some(self.code.write(&self.spare, &name)?);
        }
        Ok(self.copy.as_ref().map(|p| p.display().to_string()))
    }
}
impl Drop for Frozen { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.spare); } }

/// Every Python file of a folder beside the bot that it imports as a package.
fn package(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) {
    let Ok(list) = std::fs::read_dir(dir.join(rel)) else { return };
    for e in list.filter_map(|e| e.ok()) {
        let r = rel.join(e.file_name());
        if e.path().is_dir() { if rel.components().count() < 5 { package(dir, &r, out); } }
        else if r.extension().is_some_and(|x| x == "py") && out.len() < MOST { out.push(r); }
    }
}

/// The modules a Python file asks for by name, wherever in it: `import a, b as c`, `from a.b import c`, and the quoted
/// names of a line that imports in another way (`importlib.import_module("a")`). A name too many does no harm: only the
/// ones with a file beside the bot are read.
fn asked(text: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(text).replace("\\\r\n", " ").replace("\\\n", " ");
    let mut out: Vec<String> = Vec::new();
    let mut add = |m: &str| {
        let m = m.trim().split('.').next().unwrap_or("");
        if !m.is_empty() && m.chars().all(|c| c.is_alphanumeric() || c == '_') && !out.iter().any(|o| o == m) { out.push(m.to_string()); }
    };
    for line in text.lines().filter(|l| l.contains("import")) {
        for part in line.split('#').next().unwrap_or("").split([';', ':']) {
            let mut words = part.split_whitespace();
            match words.next() {
                Some("from") => add(words.next().unwrap_or("")),
                Some("import") => { for m in part.trim_start()["import".len()..].split(',') { add(m.split_whitespace().next().unwrap_or("")); } }
                _ if part.contains("import") => { for m in part.split(['"', '\'']).skip(1).step_by(2) { add(m); } }
                _ => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modules_a_file_asks_for() {
        let a = |s: &str| asked(s.as_bytes());
        assert_eq!(a("from truefill import Bot, rsi\nimport levels, tools.fees as f  # import not_this\n"), ["truefill", "levels", "tools"]);
        assert_eq!(a("class A(Bot):\n    def on_bar(self, bar):\n        if bar: import late; from later import x\n"), ["late", "later"]);
        assert_eq!(a("import one, \\\n    two\nfrom three import (\n    four,\n)\n"), ["one", "two", "three"]);
        assert_eq!(a("m = importlib.import_module(\"five\")\nn = __import__('six')\n"), ["five", "six"]);
        assert!(a("from . import x\nimportant = 3\nsay = 'nothing'\n").is_empty());
    }

    #[test]
    fn a_bots_code_is_its_file_and_what_it_imports_from_beside_it() {
        let dir = std::env::temp_dir().join(format!("truefill-helpers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("kit")).unwrap();
        for (f, t) in [("bot.py", "import levels\nimport kit\nimport math\n"), ("levels.py", "import deeper\nimport bot\n"), ("deeper.py", "import levels\n"), ("other.py", "x = 1\n"), ("kit/__init__.py", ""), ("kit/a.py", "y = 2\n")] {
            std::fs::write(dir.join(f), t).unwrap();
        }
        let c = Code::read(&dir.join("bot.py"));
        assert_eq!(c.beside.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["deeper.py", "kit/__init__.py", "kit/a.py", "levels.py"], "what is beside it and not imported is no part of it");
        // written somewhere else it is the same code
        let p = c.write(&dir.join("copy"), "bot.py").unwrap();
        assert!(Code::read(&p) == c);
        std::fs::write(dir.join("deeper.py"), "import levels  # changed\n").unwrap();
        assert!(Code::read(&dir.join("bot.py")) != c);
        let _ = std::fs::remove_dir_all(dir);
    }
}
