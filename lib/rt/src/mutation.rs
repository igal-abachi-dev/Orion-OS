//! Correlate a mutating inline request with its acknowledgement.
use crate::CallError;
use core::num::NonZeroU64;

/// Retain this ID for a status query. A missing cause means an unrelated
/// or malformed acknowledgement. Neither outcome authorizes replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unconfirmed {
    pub id: NonZeroU64,
    pub cause: Option<CallError>,
}

/// The caller supplies a fresh ID in its service session. The service
/// echoes it in word zero. An acknowledgement may itself describe a
/// service error. The transport never interprets the other three words.
pub fn send(
    id: NonZeroU64,
    [a, b, c]: [u64; 3],
    call: impl FnOnce([u64; 4]) -> Result<[u64; 6], CallError>,
) -> Result<[u64; 3], Unconfirmed> {
    match call([id.get(), a, b, c]) {
        Ok([echo, x, y, z, 0, 0]) if echo == id.get() => Ok([x, y, z]),
        result => Err(Unconfirmed {
            id,
            cause: result.err(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ipc_b3_ambiguous_mutation_keeps_id_and_never_repeats() {
        let id = core::num::NonZeroU64::new(77).unwrap();
        for cause in [
            quartz_abi::Error::Timeout,
            quartz_abi::Error::PeerGone,
            quartz_abi::Error::Cancelled,
        ] {
            let mut calls = 0;
            let result = send(id, [1, 2, 3], |words| {
                calls += 1;
                assert_eq!(words, [77, 1, 2, 3]);
                Err(cause.into())
            });
            assert_eq!(calls, 1);
            assert_eq!(
                result,
                Err(Unconfirmed {
                    id,
                    cause: Some(cause.into())
                })
            );
        }
        assert_eq!(
            send(id, [0; 3], |_| Ok([76, 1, 2, 3, 0, 0])),
            Err(Unconfirmed { id, cause: None })
        );
        assert_eq!(send(id, [0; 3], |_| Ok([77, 1, 2, 3, 0, 0])), Ok([1, 2, 3]));
    }
}
