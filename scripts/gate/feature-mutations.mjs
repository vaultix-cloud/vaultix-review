// Mutations are executable source changes, not manifest promises. Each must compile
// and then fail the real P1 acceptance flow. Never edit the live source tree.
export const mutations = {
  "p1-authz": {
    file: "kernel/server/src/secrets.rs",
    before: 'vx_auth::authorize(&state.pool,&who,&query.project,&query.environment,"secrets.list").await.map_err(auth_error)?;',
    after: 'let _ = &who;',
    test: "owner_signs_in_lists_metadata_logs_out_and_is_denied_after_restart",
    evidence: /left: 200\s+right: 403/
  },
  "p1-revocation": {
    file: "kernel/clients/cli/src/bin/vx.rs",
    before: "match client.logout() {",
    after: "match Ok::<(), vx_client::ApiFailure>(()) {",
    test: "the_human_cli_completes_the_journey_without_printing_or_persisting_credentials",
    evidence: /the terminal journey exits successfully/
  },
  "p1-output": {
    file: "kernel/clients/cli/src/profiles.rs",
    before: "if self.output == Output::Status {",
    after: "if false && self.output == Output::Status {",
    test: "the_human_cli_completes_the_journey_without_printing_or_persisting_credentials",
    evidence: /expected signed-in use result: not returned|transformed target output is withheld by default/
  }
};
