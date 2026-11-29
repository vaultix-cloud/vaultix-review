//! `vx-mcp`: the tool server an AI client (Claude Code) connects to over stdio.
//!
//! What it lets the model do: see which secrets exist (names and versions), ask a person to supply
//! one, and run a command a person has approved, with the secrets that command needs injected into
//! its environment. What it never does: return a value, accept a value, or run a command the model
//! chose. The model picks a profile by name; the command line, the secrets and the working directory
//! come from a profile file a person wrote (`VX_MCP_PROFILES`). By default a run returns only the exit
//! code and a message the person wrote for it: the command's output never reaches the model. A profile
//! can opt in to returning output, which then passes the output gate. Everything returned passes it.
//!
//! Limits, stated plainly: for a profile that opts in to returning output, the gate catches a value
//! printed as it is, or in hex or base64. A program that transforms a value before printing it
//! (reversing it, splitting it) is a leak the gate cannot see; a real Claude session reversed such
//! output back into the value in testing. That is why returning output is off by default, why
//! profiles are written and reviewed by people, and why the model cannot add arguments to them.
//! The exit code is still a narrow channel a hostile approved program could use.

#![allow(clippy::print_stdout, clippy::print_stderr)] // the protocol is JSON lines on stdout

use serde_json::{json, Value};
use std::io::{BufRead, Write};
use vx_client::{profiles::Profiles, Client, SecretRef};
use vx_gate::Gate;

struct Server {
    client: Result<Client, String>,
    profiles: Result<Profiles, String>,
}

fn main() {
    let profiles = Profiles::load(None);
    let server = Server { client: Client::from_env(), profiles };
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(reply) = server.handle(&message) {
            let _ = writeln!(out, "{reply}");
            let _ = out.flush();
        }
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false } })
}

impl Server {
    fn handle(&self, message: &Value) -> Option<Value> {
        let id = message.get("id")?.clone();
        let method = message["method"].as_str().unwrap_or("");
        let result = match method {
            "initialize" => json!({
                "protocolVersion": message["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "vaultix", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Vaultix holds secrets. You can see names and versions, ask the person to supply a value, and run an approved profile that uses secrets. You can never read a value; do not ask for one."
            }),
            "ping" => json!({}),
            "tools/list" => json!({ "tools": [
                tool("vaultix_profiles", "List the approved commands (profiles) you can run, with what each does.", json!({}), &[]),
                tool("vaultix_secrets_list", "List the secrets in a project environment: names and versions only, never values.",
                    json!({ "project": { "type": "string" }, "environment": { "type": "string" } }), &["project", "environment"]),
                tool("vaultix_request_value", "Ask the person to supply a missing secret. You get back scoped guidance for their signed-in terminal session; you never receive the value.",
                    json!({ "project": { "type": "string" }, "environment": { "type": "string" }, "name": { "type": "string" }, "purpose": { "type": "string" } }), &["project", "environment", "name", "purpose"]),
                tool("vaultix_run", "Run an approved profile. The secrets it needs are injected into the command, which you cannot see or change. Returns the exit code and the result message a person wrote for it. A profile may also return the command's output, with any secret value withheld.",
                    json!({ "profile": { "type": "string" } }), &["profile"]),
            ] }),
            "tools/call" => self.call(&message["params"]),
            _ => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "method not found" } })),
        };
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }

    fn call(&self, params: &Value) -> Value {
        let allowed: &[&str] = match params["name"].as_str().unwrap_or("") {
            "vaultix_profiles" => &[],
            "vaultix_secrets_list" => &["project", "environment"],
            "vaultix_request_value" => &["project", "environment", "name", "purpose"],
            "vaultix_run" => &["profile"],
            _ => return reply("Unknown Vaultix tool.", true),
        };
        let empty = serde_json::Map::new();
        let arguments = if params.get("arguments").is_none() && allowed.is_empty() { &empty }
            else if let Some(arguments) = params["arguments"].as_object() { arguments }
            else { return reply("Tool arguments must be an object.", true); };
        if arguments.len() != allowed.len() || arguments.keys().any(|key| !allowed.contains(&key.as_str()))
            || allowed.iter().any(|key| !arguments.get(*key).is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty()))) {
            return reply("Supply exactly the declared reference arguments; commands, values and credentials are not accepted.", true);
        }
        let text = |key: &str| arguments[key].as_str().unwrap_or("").to_string();
        let outcome = match params["name"].as_str().unwrap_or("") {
            "vaultix_profiles" => self.profiles_list(),
            "vaultix_secrets_list" => self.client().and_then(|c| c.list(&text("project"), &text("environment")).map(|v| v.to_string()).map_err(|e| e.to_string())),
            "vaultix_request_value" => self.request_value(&text("project"), &text("environment"), &text("name"), &text("purpose")),
            "vaultix_run" => self.run(&text("profile")),
            other => Err(format!("unknown tool {other}")),
        };
        match outcome {
            Ok(body) => reply(&body, false),
            Err(message) => reply(&message, true),
        }
    }

    fn client(&self) -> Result<&Client, String> {
        self.client.as_ref().map_err(Clone::clone)
    }

    fn profiles_list(&self) -> Result<String, String> {
        self.profiles.as_ref().map_err(Clone::clone)?.list().map(|value| value.to_string())
    }

    fn request_value(&self, project: &str, environment: &str, name: &str, purpose: &str) -> Result<String, String> {
        let reference = SecretRef { project: project.into(), environment: environment.into(), path: None, name: name.into() };
        self.client()?.request_value(&reference, purpose).map_err(|e| e.to_string())?;
        Ok(json!({"message": "Request recorded. The person signs in with vx session in their own terminal, then uses set at its hidden prompt.", "project": project, "environment": environment, "name": name}).to_string())
    }

    fn run(&self, profile_name: &str) -> Result<String, String> {
        self.profiles.as_ref().map_err(Clone::clone)?.run(self.client()?, profile_name).map(|value| value.to_string())
    }
}

/// What a tool returns passes the output gate, whatever it is.
fn reply(text: &str, is_error: bool) -> Value {
    let gate = Gate::new();
    let body = match gate.check(text) {
        Ok(()) => text.to_string(),
        Err(blocked) => format!("[output withheld by the Vaultix output gate ({blocked})]"),
    };
    json!({ "content": [{ "type": "text", "text": body }], "isError": is_error })
}
