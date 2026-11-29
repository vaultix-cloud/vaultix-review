//! Human-approved execution shared by the terminal and MCP. Profiles are local trusted
//! configuration, never model-supplied commands. This is lifecycle control, not a sandbox:
//! approved programs still have the person's filesystem/network rights.
use crate::{Client, SecretRef};
use command_group::{CommandGroup, GroupChild};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use vx_gate::Gate;
use vx_secret::Secret;
use zeroize::Zeroizing;

const MAX_OUTPUT: usize = 64 * 1024;
const MAX_FILE: u64 = 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    profiles: BTreeMap<String, Profile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Profile {
    description: String,
    argv: Vec<String>,
    secrets: Vec<Binding>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default = "thirty")]
    timeout_seconds: u64,
    #[serde(default)]
    output: Output,
    #[serde(default)]
    results: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    env: String,
    project: String,
    environment: String,
    #[serde(default)]
    path: Option<String>,
    name: String,
}

impl Binding {
    fn reference(&self) -> SecretRef {
        SecretRef { project: self.project.clone(), environment: self.environment.clone(), path: self.path.clone(), name: self.name.clone() }
    }
}

#[derive(Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Output {
    #[default]
    Status,
    Gated,
}

fn thirty() -> u64 { 30 }

impl Profiles {
    pub fn load(path: Option<&str>) -> Result<Self, String> {
        let configured = std::env::var("VX_MCP_PROFILES").ok();
        let path = path.or(configured.as_deref()).ok_or("Choose an approved profiles file with --profiles or VX_MCP_PROFILES.")?;
        let file = std::fs::File::open(path).map_err(|_| "The approved profiles file cannot be read.")?;
        let mut bytes = Zeroizing::new(Vec::new());
        file.take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(|_| "The approved profiles file cannot be read.")?;
        if bytes.len() as u64 > MAX_FILE { return Err("The approved profiles file is too large.".into()); }
        Self::parse(&bytes)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        // Parser errors can quote configuration text; never return that text to a model/log.
        let profiles: Self = serde_json::from_slice(bytes).map_err(|_| "The approved profiles document is invalid.")?;
        if profiles.profiles.is_empty() || profiles.profiles.len() > 128 { return Err("Approve between 1 and 128 profiles.".into()); }
        for (name, profile) in &profiles.profiles {
            if name.is_empty() || name.len() > 80 || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)) {
                return Err("Profile names must use letters, numbers, underscores or hyphens.".into());
            }
            profile.validate()?;
        }
        Ok(profiles)
    }

    pub fn list(&self) -> Result<Value, String> {
        let listed: Vec<Value> = self.profiles.iter().map(|(name, p)| json!({"profile": name, "description": p.description, "secrets": p.secrets.iter().map(|s| &s.name).collect::<Vec<_>>()})).collect();
        safe_result(&Gate::new(), json!({"profiles": listed}))
    }

    pub fn run(&self, client: &Client, name: &str) -> Result<Value, String> {
        let profile = self.profiles.get(name).ok_or("That profile is not approved. List the approved profiles first.")?;
        let references: Vec<_> = profile.secrets.iter().map(Binding::reference).collect();
        let values = client.redeem(&references, &format!("profile {name}")).map_err(|e| e.to_string())?;
        profile.run(values)
    }
}

impl Profile {
    fn validate(&self) -> Result<(), String> {
        if self.argv.is_empty() || self.argv.len() > 128 || self.argv[0].is_empty()
            || self.argv.iter().any(|a| a.contains('\0') || a.len() > 8192)
            || self.cwd.as_ref().is_some_and(|p| p.is_empty() || p.contains('\0'))
            || !(1..=300).contains(&self.timeout_seconds) || self.secrets.is_empty() || self.secrets.len() > 32 {
            return Err("An approved profile needs a command, 1-32 bindings and a timeout of 1-300 seconds.".into());
        }
        let mut names = BTreeSet::new();
        let mut environment = BTreeSet::new();
        for binding in &self.secrets {
            let key = binding.env.to_ascii_uppercase();
            // Case-independent uniqueness also protects profiles moved between Unix and Windows.
            if binding.env.is_empty() || binding.env.len() > 128
                || !binding.env.bytes().enumerate().all(|(i, c)| c == b'_' || c.is_ascii_alphabetic() || (i > 0 && c.is_ascii_digit()))
                || ["PATH", "SYSTEMROOT", "TEMP", "TMP", "HOME", "USERPROFILE", "LANG"].contains(&key.as_str())
                || key.starts_with("VX_") || !environment.insert(key) {
                return Err("Profile environment bindings must be unique application variables, not runtime or Vaultix settings.".into());
            }
            // The current redeem response identifies values by name. Reject ambiguous requests
            // until the resource contract supplies full scoped identities; never guess a binding.
            if binding.name.is_empty() || binding.project.is_empty() || binding.environment.is_empty() || !names.insert(&binding.name) {
                return Err("Profile secret names must be unique and each needs a project and environment.".into());
            }
        }
        Ok(())
    }

    fn run(&self, values: Vec<(String, Secret)>) -> Result<Value, String> {
        if values.len() != self.secrets.len() { return Err("The server returned an incomplete set of secret bindings.".into()); }
        let mut seen = BTreeSet::new();
        let mut gate = Gate::new();
        let mut environment = Vec::new();
        for (name, value) in &values {
            let binding = self.secrets.iter().find(|s| &s.name == name).ok_or("The server returned an unexpected secret binding.")?;
            if !seen.insert(name) { return Err("The server returned a duplicate secret binding.".into()); }
            gate.learn(value);
            environment.push((binding.env.clone(), inject_text(value)?));
        }
        let (code, stdout, stderr) = execute(self, &environment)?;
        if self.output == Output::Status {
            let message = self.results.get(&code.to_string()).cloned().unwrap_or_else(|| format!("The command exited with code {code}."));
            return safe_result(&gate, json!({"exitCode": code, "result": message, "output": "not returned: this profile returns only the exit code and its message"}));
        }
        let shown = |text: &str| if gate.check(text).is_ok() { text.to_owned() } else { "[output withheld: it contained a protected value]".into() };
        safe_result(&gate, json!({"exitCode": code, "stdout": shown(&stdout), "stderr": shown(&stderr)}))
    }
}

fn safe_result(gate: &Gate, result: Value) -> Result<Value, String> {
    gate.check_json(&result).map_err(|_| "The result was withheld by the output gate.".to_owned())?;
    Ok(result)
}

#[allow(clippy::disallowed_methods)] // trusted value path: only the approved child's environment
fn inject_text(value: &Secret) -> Result<Zeroizing<String>, String> {
    let text = std::str::from_utf8(value.expose()).map_err(|_| "A secret cannot be represented in a process environment.")?;
    if text.contains('\0') { return Err("A secret cannot be represented in a process environment.".into()); }
    Ok(Zeroizing::new(text.to_owned()))
}

struct Running(GroupChild);
impl Drop for Running {
    fn drop(&mut self) {
        // On successful parent exit, also stop any children that would otherwise retain pipes
        // or injected credentials. On Windows the dependency assigns a suspended child to a job.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

type Captured = Result<Zeroizing<String>, &'static str>;
fn capture(mut reader: impl Read + Send + 'static) -> Receiver<Captured> {
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut bytes = Zeroizing::new(Vec::new());
        let mut chunk = Zeroizing::new([0u8; 8192]);
        let mut overflow = false;
        let result = loop {
            match reader.read(&mut *chunk) {
                Ok(0) => break if overflow { Err("The approved command exceeded its output limit.") }
                    else { Ok(Zeroizing::new(String::from_utf8_lossy(&bytes).into_owned())) },
                Ok(count) => {
                    let keep = count.min(MAX_OUTPUT.saturating_sub(bytes.len()));
                    bytes.extend_from_slice(&chunk[..keep]);
                    overflow |= keep < count;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break Err("The approved command's output could not be read."),
            }
        };
        let _ = send.send(result);
    });
    receive
}

fn execute(profile: &Profile, injected: &[(String, Zeroizing<String>)]) -> Result<(i32, Zeroizing<String>, Zeroizing<String>), String> {
    let mut command = Command::new(&profile.argv[0]);
    command.args(&profile.argv[1..]).env_clear().stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for keep in ["PATH", "SystemRoot", "TEMP", "TMP", "HOME", "USERPROFILE", "LANG"] {
        if let Ok(value) = std::env::var(keep) { command.env(keep, value); }
    }
    for (name, value) in injected { command.env(name, value.as_str()); }
    if let Some(cwd) = &profile.cwd { command.current_dir(cwd); }
    let mut builder = command.group();
    #[cfg(windows)]
    builder.creation_flags(0x0800_0000).kill_on_drop(true); // CREATE_NO_WINDOW
    let mut child = Running(builder.spawn().map_err(|_| "The approved command could not start.")?);
    let out = capture(child.0.inner().stdout.take().ok_or("The command has no output pipe.")?);
    let err = capture(child.0.inner().stderr.take().ok_or("The command has no error pipe.")?);
    let deadline = Instant::now() + Duration::from_secs(profile.timeout_seconds);
    let status = loop {
        match child.0.try_wait().map_err(|_| "The command's status could not be read.")? {
            Some(status) => break status,
            None if Instant::now() >= deadline => return Err("The approved command timed out and was stopped.".into()),
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    drop(child);
    let read = |reader: Receiver<Captured>| -> Result<Zeroizing<String>, String> {
        reader.recv_timeout(Duration::from_secs(2)).map_err(|_| "The command's output did not close.")?.map_err(str::to_owned)
    };
    Ok((status.code().unwrap_or(-1), read(out)?, read(err)?))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]
mod tests {
    use super::*;
    use std::io::Write;

    const CANARY: &str = "profile-canary-9f38d204b7c6";
    fn profile(probe: &str) -> Value {
        json!({"description": "Approved test target", "argv": [std::env::current_exe().unwrap(), "--ignored", "--exact", format!("profiles::tests::{probe}"), "--nocapture"],
            "secrets": [{"env": "APP_SECRET", "name": "TOKEN", "project": "p", "environment": "e"}], "timeoutSeconds": 10})
    }
    fn parsed(value: Value) -> Profiles { Profiles::parse(&serde_json::to_vec(&json!({"profiles": {"approved": value}})).unwrap()).unwrap() }
    fn run(value: Value) -> Result<Value, String> {
        parsed(value).profiles["approved"].run(vec![("TOKEN".into(), Secret::from_string(CANARY.into()))])
    }

    #[test]
    fn strict_profiles_reject_ambiguous_bindings_and_unapproved_configuration() {
        let good = profile("probe_echo");
        let mut cases = Vec::new();
        let mut unknown = good.clone(); unknown["extra"] = json!(CANARY); cases.push(unknown);
        let mut duplicate = good.clone();
        let mut second = duplicate["secrets"][0].clone(); second["env"] = json!("OTHER"); second["project"] = json!("another-tenant");
        duplicate["secrets"].as_array_mut().unwrap().push(second); cases.push(duplicate);
        for env in ["app_secret", "VX_TOKEN", "PATH", "BAD=NAME"] {
            let mut invalid = good.clone(); let mut second = invalid["secrets"][0].clone(); second["name"] = json!("OTHER"); second["env"] = json!(env);
            invalid["secrets"].as_array_mut().unwrap().push(second); cases.push(invalid);
        }
        let mut timeout = good.clone(); timeout["timeoutSeconds"] = json!(0); cases.push(timeout);
        for value in cases {
            let result = Profiles::parse(&serde_json::to_vec(&json!({"profiles": {"approved": value}})).unwrap());
            assert!(result.is_err());
            assert!(!result.err().unwrap().contains(CANARY));
        }
        assert!(Profiles::parse(b"{not valid}").is_err());
    }

    #[test]
    fn default_withholds_all_target_output_and_gated_mode_blocks_known_values() {
        let result = run(profile("probe_echo")).unwrap();
        assert_eq!(result["exitCode"], 0);
        assert!(result.get("stdout").is_none());
        assert!(!result.to_string().contains(CANARY));
        assert!(!result.to_string().contains(&CANARY.chars().rev().collect::<String>()));
        let mut gated = profile("probe_echo"); gated["output"] = json!("gated");
        let result = run(gated).unwrap();
        assert!(result["stdout"].as_str().unwrap().contains("withheld"));
        assert!(!result.to_string().contains(CANARY));
        let mut unsafe_message = profile("probe_echo"); unsafe_message["results"] = json!({"0": CANARY});
        assert!(run(unsafe_message).is_err(), "configured result messages pass the learned-value gate too");
    }

    #[test]
    fn returned_bindings_are_exact_and_environment_values_are_representable() {
        let profiles = parsed(profile("probe_echo"));
        let p = &profiles.profiles["approved"];
        assert!(p.run(Vec::new()).is_err());
        assert!(p.run(vec![("UNREQUESTED".into(), Secret::from_string(CANARY.into()))]).is_err());
        assert!(p.run(vec![("TOKEN".into(), Secret::from_string("invalid\0value".into()))]).is_err());
    }

    #[test]
    fn nonzero_exit_and_output_overflow_are_visible_without_raw_output() {
        assert_eq!(run(profile("probe_nonzero")).unwrap()["exitCode"], 7);
        let error = run(profile("probe_large")).unwrap_err();
        assert!(error.contains("output limit"));
        assert!(!error.contains(CANARY));
        let mut missing = profile("probe_echo"); missing["argv"] = json!(["vaultix-no-such-approved-program-7492"]);
        assert!(run(missing).unwrap_err().contains("could not start"));
    }

    #[test]
    fn timeout_and_parent_exit_stop_descendants_and_close_output() {
        for probe in ["probe_timeout", "probe_parent_exit"] {
            let marker = std::env::temp_dir().join(format!("vx-profile-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            let mut value = profile(probe); value["timeoutSeconds"] = json!(2);
            value["secrets"].as_array_mut().unwrap().push(json!({"env": "MARKER", "name": "MARKER", "project": "p", "environment": "e"}));
            let profiles = parsed(value);
            let started = Instant::now();
            let result = profiles.profiles["approved"].run(vec![("TOKEN".into(), Secret::from_string(CANARY.into())), ("MARKER".into(), Secret::from_string(marker.to_str().unwrap().into()))]);
            if probe == "probe_timeout" { assert!(result.unwrap_err().contains("timed out")); }
            else { assert_eq!(result.unwrap()["exitCode"], 0); }
            assert!(started.elapsed() < Duration::from_secs(5), "execution and output cleanup are bounded");
            assert!(marker.with_extension("started").exists(), "the descendant actually started");
            std::thread::sleep(Duration::from_secs(3));
            assert!(!marker.exists(), "the descendant was stopped before its delayed side effect");
            let _ = std::fs::remove_file(marker.with_extension("started"));
        }
    }

    #[test] #[ignore = "approved subprocess fixture"]
    fn probe_echo() {
        assert!(std::env::var("VX_TOKEN").is_err());
        assert!(std::env::var("VX_TOKEN_FILE").is_err());
        let value = std::env::var("APP_SECRET").unwrap();
        assert_eq!(value, CANARY);
        println!("value={value}\nreverse={}", value.chars().rev().collect::<String>());
    }
    #[test] #[ignore = "approved subprocess fixture"]
    fn probe_nonzero() { std::process::exit(7); }
    #[test] #[ignore = "approved subprocess fixture"]
    fn probe_large() {
        std::io::stdout().write_all(&vec![b'x'; MAX_OUTPUT * 3]).unwrap();
        std::io::stderr().write_all(&vec![b'y'; MAX_OUTPUT * 3]).unwrap();
    }
    #[allow(clippy::zombie_processes)] // the runner must reap/kill this deliberately abandoned descendant
    fn descendant() {
        let marker = std::path::PathBuf::from(std::env::var("MARKER").unwrap());
        let _child = Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--exact", "profiles::tests::probe_descendant", "--nocapture"]).spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(1);
        while !marker.with_extension("started").exists() && Instant::now() < deadline { std::thread::sleep(Duration::from_millis(10)); }
        assert!(marker.with_extension("started").exists());
    }
    #[test] #[ignore = "approved subprocess fixture"]
    fn probe_timeout() { descendant(); std::thread::sleep(Duration::from_secs(30)); }
    #[test] #[ignore = "approved subprocess fixture"]
    fn probe_parent_exit() { descendant(); }
    #[test] #[ignore = "approved subprocess fixture"]
    fn probe_descendant() {
        let marker = std::path::PathBuf::from(std::env::var("MARKER").unwrap());
        std::fs::write(marker.with_extension("started"), b"ready").unwrap();
        std::thread::sleep(Duration::from_secs(3));
        std::fs::write(marker, b"unexpected surviving descendant").unwrap();
    }
}
