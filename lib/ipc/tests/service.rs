use stardust_ipc::Service;
#[test]
fn ipc_c4_stale_completion_never_mutates_replacement() {
    let mut slot = Service::new(1);
    assert_eq!(slot.admit(23u64), Some(1));
    assert_eq!(slot.admit(24), None);
    assert_eq!(slot.retire(1), Some(23));
    assert_eq!(slot.admit(25), Some(2));
    assert_eq!(slot.retire(1), None);
    assert_eq!(slot.current(1), None);
    assert_eq!(slot.current(2), Some(&25));
    assert_eq!(slot.late(), 2);
    assert_eq!(slot.retire(2), Some(25));
    assert_eq!(slot.admit(26), None);
}

#[test]
fn ipc_c4_admission_guards_construction_and_late_state() {
    let mut slot = Service::new(0);
    assert_eq!(slot.launch(|| 1), Some((1, 1)));
    assert_eq!(slot.launch(|| panic!("already live")), None);
    let mut state = 0;
    assert!(slot.apply(1, |_| state = 5));
    assert_eq!(slot.retire(1), Some(1));
    assert!(!slot.apply(1, |_| state = 6));
    assert_eq!(state, 5);
    assert_eq!(slot.launch(|| panic!("ceiling")), None);
}
