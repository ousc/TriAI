mod catalog;
mod gitcode_oauth;
mod oauth;
// Isolated provider credentials. No remote URL, arbitrary shell command, or secret returned to JS.
use super::{Reply, trusted_document};
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};
fn run(mut cmd: Command, input: &str) -> Reply<Vec<u8>> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "MISSING_TOOL")?;
    let sent = child.stdin.take().ok_or("IO")?.write_all(input.as_bytes());
    let output = child.wait_with_output().map_err(|_| "IO")?;
    if sent.is_err() || !output.status.success() {
        return Err("IO");
    }
    Ok(output.stdout)
}
fn secret(provider: &str, action: &str, token: &str) -> Reply<String> {
    #[cfg(target_os = "linux")]
    {
        let mut c = Command::new("/usr/bin/secret-tool");
        match action {
            "store" => {
                c.args(["store", "--label=TriAI"]);
            }
            "erase" => {
                c.arg("clear");
            }
            _ => {
                c.arg("lookup");
            }
        }
        c.args(["application", "triAI", "provider", provider]);
        if action == "get" {
            let out = c.output().map_err(|_| "VAULT")?;
            if out.status.success() {
                return String::from_utf8(out.stdout)
                    .map(|v| v.trim().to_owned())
                    .map_err(|_| "VAULT");
            }
            if out.status.code() == Some(1) && out.stderr.is_empty() {
                return Ok(String::new());
            }
            return Err("VAULT");
        }
        let v = run(c, token).map_err(|_| "VAULT")?;
        Ok(String::from_utf8(v).map_err(|_| "VAULT")?.trim().to_owned())
    }
    #[cfg(any(windows, target_os = "macos"))]
    {
        #[cfg(target_os = "macos")]
        let mut c = {
            let mut c = Command::new("/usr/bin/git");
            c.current_dir("/")
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .arg("credential-osxkeychain");
            c
        };
        #[cfg(windows)]
        let mut c = Command::new(r"C:\Program Files\Git\mingw64\bin\git-credential-wincred.exe");
        c.arg(action);
        let mut data = format!("protocol=https\nhost={provider}.triai.invalid\nusername=triai\n");
        if action == "store" {
            data.push_str(&format!("password={token}\n"))
        }
        data.push('\n');
        let result = String::from_utf8(run(c, &data).map_err(|_| "VAULT")?).map_err(|_| "VAULT")?;
        Ok(result
            .lines()
            .find_map(|s| s.strip_prefix("password="))
            .unwrap_or("")
            .to_owned())
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    Err("VAULT")
}
fn valid(token: &str) -> bool {
    (1..=2048).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._~+/=-".contains(&b))
}
fn get(url: &str, token: &str) -> Reply<Value> {
    if !valid(token) {
        return Err("AUTH");
    }
    #[cfg(not(windows))]
    let mut c = Command::new("/usr/bin/curl");
    #[cfg(windows)]
    let mut c = Command::new(r"C:\Windows\System32\curl.exe");
    c.args([
        "-q",
        "--silent",
        "--proto",
        "=https",
        "--max-time",
        "30",
        "--connect-timeout",
        "10",
        "--max-filesize",
        "33554432",
        "--user-agent",
        "triAI-desktop",
        "-H",
        "Accept: application/json",
        "-H",
        "@-",
        "-w",
        "\n%{http_code}",
        "--",
        url,
    ]);
    let out = run(c, &format!("Authorization: Bearer {token}\n"))?;
    let sep = out.iter().rposition(|b| *b == 10).ok_or("IO")?;
    match &out[sep + 1..] {
        b"200" => serde_json::from_slice(&out[..sep]).map_err(|_| "FORMAT"),
        b"401" => Err("AUTH"),
        b"403" => Err("DENIED"),
        b"429" => Err("RATE"),
        b"404" => Err("ABSENT"),
        _ => Err("IO"),
    }
}
fn endpoint(
    provider: &str,
    op: &str,
    repo: &str,
    number: u64,
    page: u32,
    base: &str,
    head: &str,
) -> Reply<String> {
    let gh = provider == "github";
    if op == "list" {
        return Ok(if gh {
            format!(
                "https://api.github.com/search/issues?q=is%3Apr+is%3Aopen+author%3A%40me&sort=updated&order=desc&per_page=30&page={page}"
            )
        } else {
            let routes: Value =
                serde_json::from_str(include_str!("routes.json")).map_err(|_| "FORMAT")?;
            let route = routes["routes"]["auth prs"].as_str().ok_or("FORMAT")?;
            format!(
                "https://api.gitcode.com{route}?state=open&scope=created_by_me&sort=updated&direction=desc&per_page=30&page={page}"
            )
        });
    }
    let (owner, name) = repo.split_once('/').ok_or("BAD_FRAME")?;
    if number == 0
        || ![owner, name].iter().all(|s| {
            !matches!(*s, "" | "." | "..")
                && s.len() <= 200
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    {
        return Err("BAD_FRAME");
    }
    let routes: Value = serde_json::from_str(include_str!("routes.json")).map_err(|_| "FORMAT")?;
    let id = match op {
        "view" => "pr view",
        "files" => "pr files",
        "compare"
            if [head, base].iter().all(|s| {
                matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
            }) =>
        {
            "commit compare"
        }
        _ => return Err("BAD_FRAME"),
    };
    let route = routes["routes"][id]
        .as_str()
        .ok_or("FORMAT")?
        .replace("{owner}", owner)
        .replace("{repo}", name)
        .replace("{number}", &number.to_string())
        .replace("{base}", base)
        .replace("{head}", head);
    let host = if gh {
        "https://api.github.com"
    } else {
        "https://api.gitcode.com/api/v5"
    };
    let suffix = if op == "files" {
        format!("?per_page=100&page={page}")
    } else if op == "compare" {
        "?per_page=1".into()
    } else {
        String::new()
    };
    Ok(format!(
        "{host}{}{suffix}",
        route.strip_prefix("/api/v5").ok_or("FORMAT")?
    ))
}
fn active(p: &str) -> Reply<String> {
    let manual = secret(p, "get", "")?;
    if !manual.is_empty() {
        return Ok(manual);
    }
    secret(&format!("{p}-oauth"), "get", "")
}
fn store_verified(p: &str, oauth: bool, token: &str) -> Reply<Value> {
    let key = if oauth {
        format!("{p}-oauth")
    } else {
        p.to_owned()
    };
    if !valid(token) {
        return Err("AUTH");
    }
    let url = if p == "github" {
        "https://api.github.com/user"
    } else {
        "https://api.gitcode.com/api/v5/user"
    };
    let me = get(url, token)?;
    let login = me["login"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("AUTH")?;
    secret(&key, "store", token)?;
    if secret(&key, "get", "")? != token {
        return Err("VAULT");
    }
    return Ok(json!({"login":login}));
}
#[tauri::command]
pub async fn triai_pulls(
    webview: tauri::Webview,
    provider: String,
    op: String,
    params: Value,
) -> Reply<Value> {
    trusted_document(&webview)?;
    if !matches!(provider.as_str(), "gitcode" | "github") {
        return Err("BAD_FRAME");
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        let p = provider.as_str();
        let field = |key: &str| params[key].as_str().unwrap_or("");
        let oauth_key=format!("{p}-oauth");
        match op.as_str(){
            "status"=>{
                let manual=valid(&secret(p,"get","")?);
                let oauth=valid(&secret(&oauth_key,"get","")?);
                let client=if p=="github"{option_env!("TRIAI_GITHUB_CLIENT_ID").or(Some("Ov23lii9r18KKsWgM6At"))}else{option_env!("TRIAI_GITCODE_CLIENT_ID").or(Some("c85a958a90dd452fa36ffc1973cc4f52"))};
                return Ok(json!({"manual":manual,"oauth":oauth,"connected":manual||oauth,"client":client.unwrap_or("")}));
            },
            "save"=>return store_verified(p,false,field("token")),
            "erase"|"logout"=>{
                secret(if op=="erase"{p}else{&oauth_key},"erase","")?;
                return Ok(json!(null));
            },
            "login"=>{
                let client=field("client");
                if client.is_empty()||client.len()>256||!client.bytes().all(|c|c.is_ascii_alphanumeric()||b"._-".contains(&c)){return Err("CLIENT")}
                if p=="github"{return oauth::start(client)}
                return store_verified(p,true,&gitcode_oauth::login(client)?)
            },
            "poll" if p=="github"=>return oauth::poll(),
            _=>{}
        }
        if op == "api" && p == "gitcode" {
            return catalog::execute(
                &params,
                if field("key") == "auth oauth" || params["anonymous"]==true || params["atomgit"]==true {
                    String::new()
                } else {
                    active(p)?
                }
                .as_str(),
            );
        }
        let token = active(p)?;

        if op=="contents" {
            let repo=field("repo");
            let path=field("path");
            let reference=field("ref");
            if repo.split('/').count()!=2 || !repo.bytes().all(|b|b.is_ascii_alphanumeric()||b"-_/.".contains(&b))
                || !matches!(reference.len(),40|64)||!reference.bytes().all(|b|b.is_ascii_hexdigit()) ||
                [repo,path].iter().any(|v|v.split('/').any(|c|matches!(c,""|"."|"..")||c.chars().any(char::is_control))){
                return Err("BAD_FRAME");
            }
            let encoded:String=path.bytes().map(|b|if b.is_ascii_alphanumeric()||b"-_./~".contains(&b){(b as char).to_string()}else{format!("%{b:02X}")}).collect();
            let host=if p=="github"{"https://api.github.com"}else{"https://api.gitcode.com/api/v5"};
            let response=get(&format!("{host}/repos/{repo}/contents/{encoded}?ref={reference}"),&token)?;
            if response["type"]!="file"||response["encoding"]!="base64"||response["path"]!=path{return Err("FORMAT")}
            return Ok(json!({"content":response["content"]}))
        }
        let page = params["page"].as_u64().unwrap_or(1);
        if !(1..=10000).contains(&page) {
            return Err("BAD_FRAME");
        }
        let url = endpoint(
            p,
            &op,
            field("repo"),
            params["number"].as_u64().unwrap_or_default(),
            page as u32,
            field("base"),
            field("head"),
        )?;
        get(&url, &token)
    })
    .await
    .map_err(|_| "IO")??;
    trusted_document(&webview)?;
    Ok(result)
}
