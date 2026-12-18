import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// Counts actual named results, not an intended test list. Duplicate names in
// different Rust targets are separate executions and must not be deduplicated.
export function verifyRustProof(text) {
  const rows = [...text.matchAll(/^test (?!result:)(.+) \.\.\. (.+)\r?$/gm)];
  if (!rows.length || rows.some(row => row[2].trim() !== 'ok')) throw new Error('P04_RUST_NAMED_PROOF_MISSING');
  const summaries = text.split(/\r?\n/).filter(row => row.startsWith('test result:'));
  if (!summaries.length) throw new Error('P04_RUST_SUMMARY_MISSING');
  let total = 0;
  for (const summary of summaries) {
    const match = /^test result: ok\. ([0-9]+) passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in .+$/.exec(summary);
    if (!match) throw new Error('P04_RUST_NOT_ALL_PASSED');
    const count = Number(match[1]);
    if (!Number.isSafeInteger(count) || !Number.isSafeInteger(total + count)) throw new Error('P04_RUST_COUNT_RANGE');
    total += count;
  }
  if (total === 0 || total !== rows.length) throw new Error('P04_RUST_COUNT_MISMATCH');
  return total;
}

// A successful build of an earlier checkout can have a consistent total.
// Require the decision witnesses from this single Rust integration target.
export const requiredD01 = Object.freeze([
  'd01_position::a_parent_only_cut_or_one_unaccounted_entrance_disqualifies_the_set',
  'd01_position::admission::an_invisible_prior_effect_is_not_repaired_by_starting_cold',
  'd01_position::admission::the_raw_gate_and_both_reservations_share_one_decision_point',
  'd01_position::admission::another_owners_equal_revision_is_not_a_fresh_proof',
  'd01_position::admission::a_conditional_cut_without_parent_or_child_control_filters',
  'd01_position::compatibility::keep_the_most_compatible_provable_profile_or_do_not_use_the_cache',
  'd01_position::compatibility::keeping_an_open_does_not_preserve_the_required_command',
  'd01_position::compatibility::losing_one_alias_cannot_be_hidden_and_a_separate_child_need_not_cost_parent_reads',
  'd01_position::open_observation::no_lower_receipt_and_an_error_are_not_proof_of_our_refusal',
  'd01_position::open_observation::a_duplicate_has_its_own_grant_but_not_a_new_create',
  'd01_position::open_observation::an_independent_receiver_can_refute_coverage_without_a_candidate_record',
  'd01_position::open_observation::a_successful_query_cannot_bind_another_partition_or_a_previous_request',
  'd01_position::open_observation::prior_handling_preserves_identity_without_inventing_a_create_access_sample',
  'd01_position::open_observation::both_the_open_and_the_query_must_settle_their_own_effects',
  'd01_stop::rounds::an_old_producer_cannot_take_the_new_parents_reservation',
  'd01_stop::rounds::stale_receipts_cannot_silently_complete_the_reused_number',
  'd01_stop::rounds::the_second_cut_waits_for_each_old_issuer_and_then_makes_progress',
  'd01_stop::rounds::an_unanswered_forward_does_not_become_a_second_submission',
  'd01_stop::rounds::exit_without_a_management_pair_does_not_hide_an_independent_flush',
  'd01_stop::rounds::a_lost_reason_a_failed_child_or_a_failed_sync_never_authorizes_restart',
  'd01_stop::rounds::race::a_ticket_from_another_owner_cannot_discharge_our_same_numbered_work',
  'd01_stop::rounds::race::a_cold_proof_cannot_cross_an_intervening_loss_and_reconnection',
  'd01_stop::rounds::race::one_ordered_forward_when_two_host_threads_compete',
  'd01_stop::rounds::effects::each_sync_requires_its_own_prefix_even_after_a_partial_error',
  'd01_stop::rounds::effects::withdrawing_the_second_change_cannot_erase_writes_between_the_pairs',
  'd01_stop::rounds::effects::the_first_sync_need_not_persist_later_applied_bytes',
  'd01_stop::rounds::effects::the_later_writer_also_blocks_an_uncancelled_second_claim',
  'd01_stop::rounds::effects::the_origin_replay_also_requires_an_admitted_but_unsent_writer',
  'd01_stop::rounds::dsm::a_competing_claim_cannot_turn_a_stale_approval_into_a_transfer',
  'd01_stop::rounds::dsm::the_thirteen_sdk_shapes_receive_a_separate_target_decision',
  'd01_stop::rounds::dsm::destination_coordinates_and_exact_bounds_are_not_interchangeable',
  'd01_stop::rounds::dsm::truncation_aliasing_and_unsupported_inputs_cannot_supply_authority',
  'd01_stop::windows_source::completed_source_and_returned_send_reference_are_independent',
  'd01_stop::rounds::dsm::owner::only_the_held_incarnation_and_bytes_may_reach_the_model_recipient',
  'd01_stop::stop_seals_the_unsent_parent_not_just_the_count',
]);

export function verifyD01Proof(text) {
  const names = [...text.matchAll(/^test (?!result:)(.+) \.\.\. ok\r?$/gm)].map(m=>m[1]);
  const seen = new Set(names);
  for (const key of requiredD01) if (!seen.has(key)) throw new Error('D01_REPLAY_MISSING '+key);
  if (seen.size !== names.length || [...text.matchAll(/^test result:/gm)].length !== 1) {
    throw new Error('D01_REPLAY_ONE_TARGET');
  }
  if (verifyRustProof(text) !== names.length) throw new Error('D01_REPLAY_INCOMPLETE');
  return names.filter(n=>n.startsWith('d01_')).length;
}

export function verifyTapProof(text) {
  const names = ['tests', 'pass', 'fail', 'cancelled', 'skipped', 'todo'];
  const counts = Object.create(null);
  for (const match of text.matchAll(/^# (tests|pass|fail|cancelled|skipped|todo) ([0-9]+)\s*$/gm)) {
    const count = Number(match[2]);
    if (match[1] in counts || !Number.isSafeInteger(count)) throw new Error('P04_TAP_COUNT_INVALID');
    counts[match[1]] = count;
  }
  if (names.some(name => !(name in counts)) || counts.pass === 0 || counts.pass !== counts.tests ||
      ['fail', 'cancelled', 'skipped', 'todo'].some(name => counts[name] !== 0) || /^\s*not ok\b/m.test(text)) {
    throw new Error('P04_TAP_NOT_ALL_PASSED');
  }
  return counts.pass;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  if (args.length !== 2 || !['rust', 'tap', 'd01'].includes(args[0])) throw new Error('P04_RESULT_PROOF_USAGE');
  const input = readFileSync(args[1], 'utf8');
  const count = { rust:verifyRustProof, tap:verifyTapProof, d01:verifyD01Proof }[args[0]](input);
  console.log(`P04_RESULT_PROOF kind=${args[0]} passed=${count}`);
}
