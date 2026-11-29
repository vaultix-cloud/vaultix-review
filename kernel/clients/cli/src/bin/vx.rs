//! `vx`: the human's command. A person enters a secret value here, at their own terminal, so the
//! value never passes through an AI client or its chat.
//!
//!   vx set --project P --env E [--path /x/] NAME      prompts for the value without echoing it
//!   echo -n "$VALUE" | vx set --project P --env E NAME --stdin
//!   vx list --project P --env E                       names and versions, never values

#![allow(clippy::print_stdout, clippy::print_stderr)] // this is a command-line program

use std::io::{BufRead, Read};
use vx_client::{Client, SecretRef};
use vx_secret::Secret;

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn positional(args: &[String]) -> Option<String> {
    let mut skip = false;
    for arg in args {
        if skip {
            skip = false;
        } else if ["--project", "--env", "--path"].contains(&arg.as_str()) {
            skip = true;
        } else if !arg.starts_with("--") {
            return Some(arg.clone());
        }
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str)==Some("session") { return session(&args); }
    let client = match Client::from_env() {
        Ok(client) => client,
        Err(error) => return fail(&error),
    };
    let (Some(project), Some(environment)) = (flag(&args, "--project"), flag(&args, "--env")) else {
        return fail("--project and --env are required");
    };
    match args.first().map(String::as_str) {
        Some("set") => {
            let Some(name) = positional(&args[1..]) else { return fail("name the secret: vx set --project P --env E NAME") };
            let reference = SecretRef { project, environment, path: flag(&args, "--path"), name: name.clone() };
            let value = if args.iter().any(|a| a == "--stdin") {
                let mut text = String::new();
                if std::io::stdin().read_to_string(&mut text).is_err() {
                    return fail("the value could not be read from standard input");
                }
                Secret::from_string(text.trim_end_matches(['\r', '\n']).to_string())
            } else {
                match rpassword::prompt_password(format!("Value for {name} (hidden): ")) {
                    Ok(text) => Secret::from_string(text),
                    Err(_) => return fail("the value could not be read from the terminal; use --stdin"),
                }
            };
            if value.is_empty() {
                return fail("an empty value was not stored");
            }
            match client.put(&reference, &value) {
                Ok(answer) => println!("Stored {name}, version {}.", answer["version"]),
                Err(error) => fail(&error.to_string()),
            }
        }
        Some("list") => match client.list(&project, &environment) {
            Ok(answer) => println!("{}", serde_json::to_string_pretty(&answer).unwrap_or_default()),
            Err(error) => fail(&error.to_string()),
        },
        _ => fail("usage: vx set|list --project P --env E [NAME]"),
    }
}

const HELP: &str = "Commands: list, set NAME [--path PATH], profiles, run PROFILE, logout";
const MAX_VALUE: usize = 64 * 1024;

/// A bounded frame from a human-controlled terminal or automation pipe.
fn line(input: &mut impl std::io::BufRead, limit: usize) -> Result<Option<zeroize::Zeroizing<String>>, String> {
    let mut text = zeroize::Zeroizing::new(String::new());
    let count = input.take((limit + 1) as u64).read_line(&mut text).map_err(|_| "Terminal input could not be read.")?;
    if count == 0 { return Ok(None); }
    if count > limit { return Err("Terminal input exceeded its size limit.".into()); }
    while text.ends_with(['\r', '\n']) { text.pop(); }
    Ok(Some(text))
}

fn session(args: &[String]) {
    if let Err(message) = session_inner(args) { fail(&message); }
}

/// Credentials stay in this process. All command failures unwind through logout.
fn session_inner(args: &[String]) -> Result<(), String> {
    use vx_client::profiles::Profiles;
    use zeroize::Zeroizing;
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Credentials { email: String, password: String, #[serde(default)] setup_code: Option<String> }
    let project = flag(args, "--project").ok_or("--project is required")?;
    let environment = flag(args, "--env").ok_or("--env is required")?;
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let scripted = args.iter().any(|a| a == "--stdin-auth");
    let (email, password, code) = if scripted {
        let text = line(&mut input, 16 * 1024)?.ok_or("Credentials were not supplied.")?;
        let c: Credentials = serde_json::from_str(&text).map_err(|_| "Credentials must be one JSON line with email, password and optional setupCode.")?;
        (c.email, Secret::from_string(c.password), c.setup_code.map(Zeroizing::new))
    } else {
        let email = flag(args, "--email").ok_or("--email is required")?;
        let code = if args.iter().any(|a| a == "--setup") { Some(Zeroizing::new(rpassword::prompt_password("One-time setup code: ").map_err(|_| "Setup code could not be read.")?)) } else { None };
        let password = Secret::from_string(rpassword::prompt_password("Password (hidden): ").map_err(|_| "Password could not be read.")?);
        (email, password, code)
    };
    let anonymous = Client::anonymous()?;
    if let Some(code) = code {
        let organization = flag(args, "--organization").ok_or("--organization is required for first-owner setup")?;
        anonymous.setup(&code, &email, &password, &organization, &project, &environment).map_err(|e| e.to_string())?;
        println!("Owner created.");
    }
    let client = anonymous.login(&email, &password).map_err(|e| e.to_string())?;
    drop(password);
    println!("Signed in. {HELP}. This session expires after 15 minutes.");
    let profiles = Profiles::load(flag(args, "--profiles").as_deref());
    let outcome = commands(&client, &profiles, &mut input, scripted, &project, &environment);
    // Logout and EOF, command failures and malformed/oversized input all revoke the session.
    match client.logout() {
        Ok(_) => {},
        Err(e) if e.status == 401 => {},
        Err(e) => return Err(format!("Sign-out could not be confirmed: {e}")),
    }
    println!("Signed out.");
    match client.list(&project, &environment) {
        Err(e) if e.status == 401 => println!("Access denied: the signed-out session is no longer valid."),
        _ => return Err("Session revocation could not be verified.".into()),
    }
    outcome
}

fn commands(client: &Client, profiles: &Result<vx_client::profiles::Profiles, String>, input: &mut impl std::io::BufRead, scripted: bool, project: &str, environment: &str) -> Result<(), String> {
    let mut failed = false;
    while let Some(command) = line(input, 4096)? {
        let words: Vec<_> = command.split_whitespace().collect();
        if words.as_slice() == ["logout"] { break; }
        let result = match words.as_slice() {
            [] => continue,
            ["list"] => client.list(project, environment).map_err(|e| e.to_string()).map(|value| println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default())),
            ["profiles"] => profiles.as_ref().map_err(Clone::clone).and_then(|p| p.list()).map(|result| println!("{result}")),
            ["run", name] => profiles.as_ref().map_err(Clone::clone).and_then(|p| p.run(client, name)).and_then(|result| {
                println!("{result}");
                if result["exitCode"] == 0 { Ok(()) } else { Err("The approved command did not succeed.".into()) }
            }),
            ["set", name] | ["set", name, "--path", _] => {
                let path = words.get(3).map(|s| s.to_string());
                let value = if scripted {
                    // The next line is a JSON string; a value never becomes argv or a command.
                    let text = line(input, MAX_VALUE * 6 + 4)?.ok_or("The value was not supplied.")?;
                    serde_json::from_str::<String>(&text).map(Secret::from_string).map_err(|_| "A scripted value must be one JSON string on the next line.".to_owned())
                } else {
                    rpassword::prompt_password(format!("Value for {name} (hidden): ")).map(Secret::from_string).map_err(|_| "The value could not be read from the terminal.".into())
                };
                value.and_then(|value| {
                    if value.is_empty() || value.len() > MAX_VALUE { return Err("A value must be between 1 byte and 64 KiB.".into()); }
                    let reference = SecretRef {project: project.into(), environment: environment.into(), path, name: name.to_string()};
                    client.put(&reference, &value).map_err(|e| e.to_string()).map(|answer| println!("Stored {name}, version {}.", answer["version"]))
                })
            }
            _ => Err(HELP.into()),
        };
        if let Err(message) = result { eprintln!("{message}"); failed = true; }
    }
    if failed && scripted { Err("One or more session commands failed; the session was signed out.".into()) } else { Ok(()) }
}

fn fail(message: &str) {
    eprintln!("vx: {message}");
    std::process::exit(1);
}
