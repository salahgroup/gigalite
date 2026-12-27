use crate::db::engine::{Ctx, OpenSpec, connect};
use crate::db::{Error, Res, count, io};
use crate::lang::tr;
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Default, Debug, Clone, PartialEq)]
pub struct Cli {
    pub file: Option<PathBuf>,
    pub sql: Vec<PathBuf>,
    pub csv: Vec<PathBuf>,
    pub table: Option<String>,
    pub readonly: bool,
    pub quit: bool,
    pub settings: Option<PathBuf>,
    pub help: bool,
    pub version: bool,
    pub error: Option<String>,
}

pub fn parse(args: impl Iterator<Item = OsString>) -> Cli {
    let mut c = Cli::default();
    let mut a = args;
    while let Some(x) = a.next() {
        let mut value = || a.next().filter(|v| !v.is_empty());
        let missing = match x.to_str().unwrap_or("") {
            "-h" | "--help" => {
                c.help = true;
                false
            }
            "-v" | "--version" => {
                c.version = true;
                false
            }
            "-q" | "--quit" => {
                c.quit = true;
                false
            }
            "-R" | "--read-only" => {
                c.readonly = true;
                false
            }
            "-s" | "--sql" => value().map(|v| c.sql.push(v.into())).is_none(),
            "--import-csv" => value().map(|v| c.csv.push(v.into())).is_none(),
            "-t" | "--table" => value().map(|v| c.table = Some(v.to_string_lossy().into())).is_none(),
            "-S" | "--settings" => value().map(|v| c.settings = Some(v.into())).is_none(),
            o if o.starts_with('-') && !std::path::Path::new(&x).exists() => {
                c.error = Some(format!("{} : {o}", tr("Option inconnue")));
                false
            }
            _ => {
                c.file = Some(x.into());
                false
            }
        };
        if missing {
            c.error = Some(tr("Il manque une valeur après une option").into());
        }
    }
    c
}

pub fn batch(c: &Cli) -> Option<i32> {
    crate::lang::choose(&crate::ui::Settings::load_from(c.settings.as_deref()).lang);
    if !(c.help || c.version || c.quit || c.error.is_some()) {
        return None;
    }
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::System::Console::AttachConsole(windows::Win32::System::Console::ATTACH_PARENT_PROCESS);
    }
    if c.version {
        println!("GigaLite {} · SQLite {}", env!("CARGO_PKG_VERSION"), rusqlite::version());
        return Some(0);
    }
    if c.help || c.error.is_some() {
        if let Some(e) = &c.error {
            eprintln!("{e}\n");
        }
        println!("{}", tr("gigalite [options] [base | projet | fichier CSV]\n\n  -s, --sql <fichier>      Exécuter ce script après l'ouverture\n  --import-csv <fichier>   Importer ce fichier CSV\n  -t, --table <table>      Table à afficher, ou destination de l'import\n  -q, --quit               Tout faire sans fenêtre, enregistrer, puis quitter\n  -R, --read-only          Ouvrir en lecture seule\n  -S, --settings <fichier> Utiliser ce fichier de réglages\n  -v, --version            Afficher la version\n  -h, --help               Afficher cette aide"));
        return Some(i32::from(c.error.is_some()));
    }
    match work(c) {
        Ok(m) => {
            println!("{m}");
            Some(0)
        }
        Err(e) => {
            eprintln!("{e}");
            Some(1)
        }
    }
}

pub fn work(cli: &Cli) -> Res<String> {
    let file = cli.file.clone().ok_or_else(|| Error(tr("Indiquez une base").into()))?;
    let s = crate::ui::Settings::load_from(cli.settings.as_deref());
    let spec = OpenSpec { readonly: cli.readonly, create: true, cache_mb: s.cache_mb, foreign_keys: s.foreign_keys, extensions: s.extensions.clone(), trusted: s.trusted_schema, ..OpenSpec::file(file) };
    let c = connect(&spec, true)?;
    let ctx = Ctx::detached();
    let mut out = vec![];
    for f in &cli.csv {
        let mut o = io::sniff_csv(f)?;
        if let Some(t) = &cli.table {
            o.table = t.clone();
        }
        c.execute_batch("BEGIN IMMEDIATE")?;
        out.push(count(io::import_csv(&c, &ctx, f, &o)?, tr("ligne importée")));
        c.execute_batch("COMMIT")?;
    }
    for f in &cli.sql {
        out.push(format!("{} instructions", crate::db::thousands(io::run_file(&c, &ctx, f)?)));
    }
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Cli {
        parse(a.iter().map(|s| OsString::from(*s)))
    }

    #[test]
    fn options_et_travail_sans_fenetre() {
        assert_eq!(p(&["-t", "x", "-R", "a b.db"]), Cli { table: Some("x".into()), readonly: true, file: Some("a b.db".into()), ..Default::default() });
        assert!(p(&["--sql"]).error.is_some() && p(&["--nimp"]).error.is_some());
        let d = tempfile::tempdir().unwrap();
        let f = |n: &str, t: &str| {
            let p = d.path().join(n);
            std::fs::write(&p, t).unwrap();
            p.to_string_lossy().to_string()
        };
        let db = d.path().join("n.db").to_string_lossy().to_string();
        let csv = f("v.csv", "a;b\n1;x\n2;\n");
        let sql = f("s.sql", "BEGIN; CREATE TABLE u(x);\nINSERT INTO u VALUES(1),(2);\nCOMMIT; VACUUM; INSERT INTO u SELECT a FROM t; SELECT * FROM u;");
        work(&p(&["-q", "--import-csv", &csv, "-t", "t", "-s", &sql, &db])).unwrap();
        let c = rusqlite::Connection::open(&db).unwrap();
        assert_eq!(c.query_row("SELECT count(*) FROM u", [], |r| r.get::<_, i64>(0)).unwrap(), 4);
        let bad = f("bad.sql", "DELETE FROM u; NOPE;");
        assert!(work(&p(&["-q", "-s", &bad, &db])).is_err());
        assert_eq!(c.query_row("SELECT count(*) FROM u", [], |r| r.get::<_, i64>(0)).unwrap(), 4);
    }
}
