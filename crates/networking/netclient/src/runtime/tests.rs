//! Focused tests for runtime state transitions.

use super::election::retry_candidate;
use super::*;

/// Build a deterministic peer identifier for reducer tests.
fn peer(value: u8) -> PeerId {
    PeerId::from([value; 32])
}

/// Ensures retries rotate over sorted eligible members and skip the previous referee.
#[test]
fn replacement_candidate_rotates_over_sorted_roster_without_previous_referee() {
    let previous = peer(3);
    let roster = Roster::new(1, [previous, peer(1), peer(2), peer(4)]).expect("valid roster");

    assert_eq!(retry_candidate(&roster, Some(previous), 0), Some(peer(1)));
    assert_eq!(retry_candidate(&roster, Some(previous), 1), Some(peer(2)));
    assert_eq!(retry_candidate(&roster, Some(previous), 2), Some(peer(4)));
    assert_eq!(retry_candidate(&roster, Some(previous), 3), Some(peer(1)));
    assert_eq!(
        retry_candidate(
            &Roster::new(1, [previous]).expect("single-member roster"),
            Some(previous),
            0
        ),
        None
    );
}

/// Ensures admission requires both the signed boundary and application restore.
#[test]
fn admission_waits_for_boundary_and_application_restore_acknowledgment() {
    let mut progress = AdmissionProgress::default();
    assert!(progress.confirm_state_restored().is_err());
    assert!(progress.record_boundary(7).expect("record boundary"));
    assert!(
        progress
            .confirm_state_restored()
            .expect("confirm restored state")
    );
    assert!(
        !progress
            .record_boundary(7)
            .expect("duplicate boundary is idempotent")
    );
    assert!(progress.record_boundary(8).is_err());
}

/// Final action batches remain signable while the reducer collects them.
#[test]
fn action_batches_are_signable_until_log_collection_ends() {
    use turnstate::TurnPhase;

    assert!(super::turns::action_batch_phase_is_valid(Some(
        TurnPhase::Open
    )));
    assert!(super::turns::action_batch_phase_is_valid(Some(
        TurnPhase::CollectingLogs
    )));
    assert!(!super::turns::action_batch_phase_is_valid(Some(
        TurnPhase::WaitingForAiLogs
    )));
    assert!(!super::turns::action_batch_phase_is_valid(Some(
        TurnPhase::AwaitingResolution
    )));
    assert!(!super::turns::action_batch_phase_is_valid(None));
}
