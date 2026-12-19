#[path = "../../../tests/model/cspace.rs"]
mod cspace;
#[test]
fn qa_a1_seeded_authority_histories() {
    cspace::campaign()
}
#[test]
fn qa_a1_amplification_is_detected() {
    cspace::mutation()
}
#[test]
fn qa_a1_closed_ancestor_and_exhaustion() {
    cspace::fixtures()
}
