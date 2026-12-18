//! Inter-process communication primitives.
//!
//! Endpoints provide synchronous rendezvous IPC.
//! Notifications provide asynchronous signalling.

/// Endpoint object (kernel-side).
pub struct Endpoint {
    // waiting sender / receiver queues will live here
    _private: (),
}

/// Notification object (kernel-side).
pub struct Notification {
    // bitfield + waiting threads
    _private: (),
}

/// Perform a synchronous send/receive on an endpoint.
///
/// Real implementation will transfer message registers and
/// optionally transfer capabilities according to the MessageInfo.
pub fn endpoint_call(_ep: &Endpoint, _info: nova_abi::MessageInfo) {
    // stub
}
