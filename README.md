# Vaultix

> **Historical review snapshot.** This repository preserves an earlier implementation and its design notes. The build, installation and roadmap below apply to this snapshot only. See the [Vaultix organization overview](https://github.com/vaultix-cloud#readme) for current project status. Use only synthetic data when reviewing this code.

**Secrets you own. Built for Secrets and AI.**

> **Pre-release.** Vaultix is not production software yet. Do not store production
> secrets in it. The database layout and API are still changing. See
> [pre-release rules](docs/0118-pre-release.md). AI agents deploying Vaultix follow
> [INSTALL-FOR-AI.md](INSTALL-FOR-AI.md), including what may and may not be pasted in chat.

Vaultix is being rewritten as a Rust engine in `kernel/`, under the
[kernel/platform/control architecture](docs/0136-kernel-platform-control-and-schemas.md).
The locally built image still ships the inherited engine in `platform/engine/`, which
shrinks as complete workflows move. Owner: AngryVibes LLC. Host: shippin.ai.

Start with the [complete execution path](docs/0147-execution-path.md): extend the
absorbed kernel through signed-in secret use, shared domain patterns, the owned UI,
independent installation, safe data cutover and complete inherited-engine retirement.
**P1 implements signed-in secret use; next is P2, scoped resource ownership.**
Each packet lands only with its exact-commit full gate receipt. The isolated kernel image is proven;
the default delivery and existing instances have not switched to it yet.

**Vaultix.cloud** is the primary product; **DevSCIF.com** is the enterprise and
government-tailored suite. Every existing product-code module is subject to
the [methodical authorship review](docs/0021-product-authorship-review.md).
These destinations and the review program do not establish hosted readiness
or government certification.

The earlier [React/Go/Rust migration plan](docs/0027-native-stack-and-ai-migration.md)
records migration and recovery obligations; its target stack is superseded by 0136.
The [module map](docs/migration/README.md) tracks source coverage without counting
discovery as completed rewriting.

The [earlier execution queue](docs/0069-execution-goal.md) records
[built-in identity and optional federation](docs/0074-built-in-and-federated-identity.md),
including native remote sign-in, then carries the same
acceptance method through core/UI/AI migration and owned-infrastructure release.

Project contributors use the [portable AI skills and local journal](.ai/README.md)
for CO-STAR alignment, source-grounded plans, evidence checks and resumable work.
Visible conversations and task records stay locally under `.ai/data/`; tracked
schemas and folder context routes keep the workflow consistent across clients.

The [capability product plan](docs/0049-capability-product-plan.md) groups the
product scope, acceptance gaps, UI direction, proposed service previews and AI
workspace phases. Explore it locally with `node scripts/serve-capability-plan.mjs`
at **http://127.0.0.1:4310**. This is a read-only planning view; the application
remains at port 8200. [Catalog and source maps](docs/capabilities/README.md).

The [visual and loading system](docs/0028-visual-loading-system.md) defines owned
vector artwork, purposeful depth, responsive behavior and measured payload gates.

Software capabilities are included for self-hosted and hosted instances.
Membership is not a feature paywall. Permissions, approval policies, and
operational controls still apply. Full enterprise parity and the complete
native UI migration are **in progress**, not release claims.

## Run your instance

The current delivery priority is **self-hosted Vaultix on the owner's hardware**.
Builds and verification run locally; GitHub Actions and GHCR are optional.
See [self-hosted builds and review](docs/0048-self-hosted-builds.md).

Step-by-step deployment, written for AI agents and usable by people:
[INSTALL-FOR-AI.md](INSTALL-FOR-AI.md). A fresh install prints a one-time setup code;
the first owner needs it to create their account.

For managed installation and updates, use the compiled
[`vaultix server` lifecycle](docs/0109-native-install-and-upgrade.md), including
adoption of a supported existing deployment. The
[native Linux CLI installer](docs/0111-native-cli-installation.md) installs and
updates both Vaultix command names from signed releases. Windows CLI activation
and public signed-release publication remain open delivery gates.

1. For a new instance, copy `compose/self.env.example` to `compose/vaultix.env`.
   Keep an existing operator configuration when upgrading.
2. Set your public URL, database password, encryption key, and authentication
   secret. Preserve existing encryption keys when upgrading.
3. Build and verify committed source with `node scripts/build-self-hosted.mjs`
   after preparing the prerequisites in the self-hosted guide. Set
   `VAULTIX_ENGINE_IMAGE` to the successful receipt's image ID, then run
   `bash scripts/up.sh`. With no image override, `up.sh` builds local development
   source; that shortcut does not produce an acceptance receipt.
4. Open **http://127.0.0.1:8200/**. Health: `GET /api/status`.

The root opens the full application: first-instance setup when needed, login
for signed-out users, and the project dashboard for signed-in users. Optional
Clyffy setup/reference help is at `/help` and in the application Help menu.

For a new instance, name your organization, then create the owner with your own
email and password. The suggested organization name is editable; there is no
shared default password. Web setup starts invite-only with email/password login.
Configure federation and public signup later in settings. Both setup steps have
contextual help and guided dialogs. [Setup behavior and acceptance](docs/0050-organization-first-setup.md).

The default stack builds `platform/engine/Dockerfile.standalone-vaultix` and runs
PostgreSQL plus **Dragonfly**. Redis and AWS ElastiCache can be configured
explicitly; see [cache deployment](docs/0017-cache-deployment.md). Cache
settings use `VAULTIX_CACHE_*`; existing `REDIS_*` configuration remains
compatible. The legacy panel is an optional Compose profile, not the product
entry point or a replacement secrets store.

Native development uses `scripts/run-core.sh` and
`cd platform/engine/frontend && npm run dev`. Start the configured database/cache first.
The standalone image and backend install use npm 10.9.0 because newer npm
rejects a missing optional ARM package in the pinned QUIC dependency.

## Clyffy and Codex

Clyffy is Vaultix's secrets specialist. Your local Codex sign-in powers the
assistant; Vaultix sign-in separately authorizes access to projects and references.
Vaultix does not collect your ChatGPT session or an OpenAI API key.

After signing in with the Vaultix CLI, run `vaultix auth status`, then
`vaultix mcp config` for a credential-free configuration fragment. Add that
fragment to your existing Codex configuration and reconnect. `vaultix mcp`
uses the locally stored credential to call this instance's existing core MCP;
it never loads the local secret-value store. Direct HTTP at
`/api/v1/vaultix/mcp` remains available for public guidance and authenticated clients.

The native MCP teaches setup through the same authored catalog and configure
steps used by the UI. Authenticated clients can list projects and secret
references through the same actions as the native reference browser. Values
and mutations are excluded. Native built-in remote login and live acceptance
of the optional Nomen profile remain separate delivery gates.
See [AI setup and specialist instructions](platform/engine/ai/README.md), also included
in the image at `/backend/ai`.

Secret values belong in the authenticated vault UI and the target application
process. Clyffy receives references only. Never inject secrets into the AI
process itself or paste values into a prompt.

## API and migration

- [Native core API](contracts/vaultix.core.v1.json): product identity, catalog,
  configure steps, specialist instructions, and authenticated project/reference
  actions shared by the UI and MCP.
- [Migration and release gates](docs/0016-native-vaultix.md): what is implemented,
  what remains inherited, and the evidence required for enterprise parity.
- [Legacy panel contract](contracts/shippin.vaultix.panel.v1.json): compatibility
  reference, not the new core contract.

Legacy engine routes remain available for existing clients during the migration.
They are not a metadata-only AI API. Nomen issuer/session integration still needs
end-to-end verification. Mesh work does not belong in this checkout.

## Local CLI

Build both native command names, `vaultix` and `vaultixl`, from committed source
with `node scripts/build-cli.mjs`. The receipt under `.cache/cli-build-*` lists
Linux/amd64 and Windows/amd64 binaries and their SHA-256 hashes. These are the
same Go program, with no vendor CLI dependency or global installation.
`login --domain=https://vaultix.cloud` selects the public instance; `--api`
remains a compatible alias. A fresh configuration defaults to Vaultix.cloud;
existing self-hosted configurations are preserved.

**Hosted interactive login remains unfinished:** domain selection is supported,
but built-in device authorization and instance method discovery remain to be
implemented. The current terminal default selects Nomen; its public-client
registration and server binding also remain unfinished. Vaultix must support
built-in identity, optional federation, or both, without requiring Nomen for
built-in operation. See the
[CLI delivery and capability gaps](docs/0073-native-cli-domain-and-capabilities.md).

The Go CLI provides an encrypted local copy and application-process injection:

```sh
go build -o vaultix ./cmd/vaultix
printf '%s\n' "$TOKEN" | vaultix login
vaultix init --project t-<tenant-uuid> --env dev --path /
vaultix pull
printf 'value' | vaultix set API_KEY
vaultix push
vaultix run -- npm run dev
```

Login credentials and data keys use the OS keyring. On POSIX headless hosts,
create a private directory (`0700`) and pass `login --credential-file` to save
login credentials in a private (`0600`) file. Windows uses Credential Manager.
`VAULTIX_TOKEN_FILE` remains an externally managed, read-only override; login
refuses active overrides so a new sign-in is not silently ignored.
The separate local data-key file uses `init --key-file` on POSIX hosts; Windows
refuses this fallback before writing a key and uses Credential Manager instead.
Local entries use AES-256-GCM.
Resolve sync conflicts explicitly; the daemon does not silently overwrite them.
`vaultix run` requires a successful online pull before starting the application.
Denied access, expired credentials and network failures stop the command even
when a local copy exists. `vaultix run --offline -- ...` explicitly uses that
copy without checking current server access or revocation. Offline mode cannot
revoke values already copied to the host and is not an AI injection boundary.

For a registered Nomen public client, `vaultix login --sso --domain <instance>
--issuer <issuer> --client-id <public-client-id>` prints a browser approval link
that can be opened on another device. It requires protected Vaultix access
before saving sign-in. The CLI requests `openid profile email offline_access`;
use `--scope` for the scopes registered for your public client. When the issuer
grants a refresh token, saved sessions renew before expiry and preserve rotated
tokens across CLI and MCP processes. Interrupted or rejected renewal requires
sign-in again. External token overrides are never renewed or rewritten.
Live Nomen registration, authority mapping and renewal acceptance remain release
gates; a device-flow fixture is not that proof.
`logout` forgets the local credential, not the issuer's session. See
[headless login and AI acceptance](docs/0067-headless-ai-login.md) and
[session renewal and recovery](docs/0068-device-session-renewal.md).

## Checks

Publish reviewed source from a clean, committed `main`:

```sh
bash scripts/publish-github.sh --check
bash scripts/publish-github.sh --push
```

The preflight verifies the existing destination, committed Dockerfiles and remote
ancestry. Publication preserves Git history and pushes the checked commit. It
does not create a repository or configure authentication. Pushes do not start
cloud Actions; both workflows are manual-only. Build and verify the commit on
your own hardware. A successful source push is not image publication or
deployment. See [publication acceptance](docs/0041-publication-history.md).

```sh
node scripts/test-publication.mjs
go test ./...
(cd panel && go test ./...)
bash scripts/check-owned.sh
(cd platform/engine/frontend && npm run build)
docker build -f platform/engine/Dockerfile.standalone-vaultix -t vaultix:smoke core
bash scripts/smoke-image.sh vaultix:smoke dragonfly
bash scripts/smoke-image.sh vaultix:smoke redis
docker build --target backend-build -f platform/engine/Dockerfile.standalone-vaultix -t vaultix:verify-backend core
node scripts/test-unit-core.mjs
node scripts/test-core.mjs dragonfly
node scripts/test-core.mjs redis
```

A passing unit suite does not establish a working deployment. Before release,
complete the image/database/cache smoke test and the workflow acceptance gates
in the migration document. No snapshot fetches, clones, or remote connections.
