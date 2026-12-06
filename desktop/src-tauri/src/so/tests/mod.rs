// SPDX-License-Identifier: FSL-1.1-MIT
//! Step 6 (A/R/X/N/P, exec) tests are the `exec_*` and `link_cmd_tests` modules below.
//! Step 1 (T1-T32), step 2 (T1-T28, speech-to-text) and step 3 (R/P/A/F/I, fast rules) Rust tests. Fakes only; no OS calls. Time is injected.
mod fncheck_tests;
mod hotkey_tests;
mod ipc_acl_tests;
mod nav_tests;
mod panel_tests;
mod settings_tests;
mod watcher_tests;
mod stt_bench;
mod stt_engine_log;
mod stt_model_tests;
mod stt_review_tests;
mod stt_tests;
mod wer_tests;
mod rules_support;
mod rules_seam_tests;
mod rules_tests;
#[cfg(debug_assertions)]
mod rules_debug_input_tests;
mod rules_release_tests;
mod brain_support;
mod brain_plan_tests;
mod brain_prompt_tests;
mod brain_http_tests;
mod brain_keys_tests;
mod brain_flow_tests;
mod brain_seam_tests;
mod brain_ipc_tests;
mod brain_release_tests;
#[cfg(debug_assertions)]
mod brain_fake_tests;
#[cfg(target_os = "macos")]
mod brain_keychain_real;
mod link_support;
mod link_pairing_tests;
mod link_token_tests;
mod link_protocol_tests;
mod link_handshake_tests;
mod link_session_tests;
mod link_ipc_tests;
#[cfg(target_os = "macos")]
mod link_keychain_real;
mod exec_support;
mod exec_ops_tests;
mod exec_risk_tests;
mod exec_tests;
mod exec_seam_tests;
mod link_cmd_tests;
#[cfg(target_os = "macos")]
mod exec_real_link_tests;
mod rig_browser_tests;
mod rig_release_tests;
// Step 7a (risk, approval, block, stop, activity log, Docs paste, Calendar Save).
mod brain_timed_keys_tests;
mod brain_writer_tests;
mod exec_approval_tests;
mod hotkey_chord_tests;
mod safety_activity_tests;
mod safety_approval_tests;
mod safety_controls_tests;
mod safety_review_tests;
mod exec_inc3_tests;
mod safety_risk_tests;
mod brain_draft_tests;
mod exec_draft_tests;
#[cfg(target_os = "macos")]
mod exec_paste_tests;
mod safety_review_eval_tests;
// Step 7a increment 6 (wiring). `wire_seam_tests` is gated off until the builder adds the seams it names
// (see its header); the tester removes the `cfg` then. `wire_pieces_tests` runs now.
mod wire_pieces_tests;
#[cfg(any())]
mod wire_seam_tests;
