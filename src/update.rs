use crate::lang::{tr, trf};
use crate::db::{Error, Res};
use std::time::Duration;

pub const URL: &str = match option_env!("GIGALITE_UPDATE_URL") {
    Some(u) => u,
    None => "",
};

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub page: String,
}

fn numbers(v: &str) -> Vec<u64> {
    v.trim_start_matches(['v', 'V']).split(['-', '+']).next().unwrap_or("").split('.').map(|n| n.parse().unwrap_or(0)).collect()
}
pub fn newer(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (numbers(a), numbers(b));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}
fn web(u: &str) -> bool {
    u.starts_with("https://") || cfg!(test) && u.starts_with("http://127.0.0.1:")
}
pub fn parse(j: &str) -> Res<Release> {
    let v: serde_json::Value = serde_json::from_str(j)?;
    let get = |a: &str, b: &str| v[a].as_str().or(v[b].as_str()).unwrap_or_default().trim().to_string();
    let r = Release { version: get("version", "tag_name"), page: get("url", "html_url") };
    if r.version.is_empty() || !web(&r.page) {
        return Err(tr("Réponse inattendue : il manque la version ou l'adresse de téléchargement").into());
    }
    Ok(r)
}
pub fn check(url: &str) -> Res<Option<Release>> {
    if !web(url) {
        return Err(tr("L'adresse doit commencer par https://").into());
    }
    let a: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).https_only(!cfg!(test)).user_agent("GigaLite").build().into();
    let e = |e: ureq::Error| Error(trf!("Vérification impossible : {e}", "Cannot check: {e}"));
    let t = a.get(url).call().map_err(e)?.body_mut().with_config().limit(1 << 20).read_to_string().map_err(e)?;
    let r = parse(&t)?;
    Ok(newer(&r.version, env!("CARGO_PKG_VERSION")).then_some(r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn versions() {
        assert!(newer("v1.10.0", "1.9.9") && newer("2", "1.9") && newer("1.0.1", "1.0"));
        assert!(!newer("1.0", "1.0.0") && !newer("0.9", "1.0") && !newer("abc", "0.1"));
        assert_eq!(parse(r#"{"tag_name":"v9.1","html_url":"https://x.test/r"}"#).unwrap().version, "v9.1");
        assert!(parse(r#"{"version":"9","url":"file:///C:/x.exe"}"#).is_err());
        assert!(check("file:///x").is_err() && check("http://x.test/v.json").is_err());
        assert!(parse(r#"{"version":"9","url":"http://x.test"}"#).is_err());
    }
    #[test]
    fn lecture_par_le_reseau() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let u = format!("http://{}/v.json", l.local_addr().unwrap());
        let t = std::thread::spawn(move || {
            for v in ["99.0", "0.0.1"] {
                let (mut s, _) = l.accept().unwrap();
                let _ = s.read(&mut [0u8; 4096]).unwrap();
                let b = format!("{{\"version\":\"{v}\",\"url\":\"https://x.test\"}}");
                write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()).unwrap();
            }
        });
        assert_eq!(check(&u).unwrap().unwrap().version, "99.0");
        assert_eq!(check(&u).unwrap(), None);
        t.join().unwrap();
    }
}
