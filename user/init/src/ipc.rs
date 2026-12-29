use orion_rt::{
    Thread,
    calls::{Action::*, *},
};
use quartz_abi::Error;
const FOREVER: u64 = u64::MAX;
pub(super) fn run(t: Thread<'_>, role: u64) -> ! {
    let h = t.boot.handles[0];
    let until = (1 << 63) - 2;
    let mut data = [0x77; 1024];
    let delayed = role >= 0x75;
    if role % 2 == 0 {
        if Receive.short(h, 0, [0; 4]) != Err(Error::Denied.into()) {
            exit(1)
        }
        for i in 1..=34 {
            if Call.short(h, FOREVER, [i, 22, 33, 44]) != Ok([i + 1, 222, 333, 444, 0, 0]) {
                exit(2)
            }
        }
        let msg = [0xaa; 1024];
        if Call.medium(h, until, &msg, &mut data) != Ok([3, 0, 0, 0, 0, 0])
            || data[..3] != *b"abc"
            || data[3..].iter().any(|&v| v != 0)
        {
            exit(3)
        }
        if Call.medium(h, until, b"too long", &mut []) != Err(Error::Invalid.into()) {
            exit(4)
        }
        if close(h) != Ok(0) {
            exit(5)
        }
        exit(0x74)
    }
    let local = endpoint().unwrap_or_else(|_| exit(6));
    if close(local) != Ok(0) || Call.short(h, 0, [1; 4]) != Err(Error::Denied.into()) {
        exit(7)
    }
    let mut msg = Receive
        .short(h, FOREVER, [0; 4])
        .unwrap_or_else(|_| exit(8));
    for i in 1..=34 {
        if msg[..5] != [i, 22, 33, 44, 0xbad6e] || msg[5] == 0 {
            exit(9)
        }
        // Process a batch of synthetic records in the delayed half.
        if (i > 17) != delayed {
            let mut sum = 0u64;
            for v in 0..32768 {
                sum = core::hint::black_box(sum.rotate_left(5) ^ v)
            }
            core::hint::black_box(sum);
        }
        let token = msg[5];
        let result = ReplyReceive.short(
            token,
            if i == 34 { 0 } else { FOREVER },
            [i + 1, 222, 333, 444],
        );
        if i == 34 {
            if result != Err(Error::Timeout.into())
                || Reply.short(token, 0, [1; 4]) != Err(Error::Stale.into())
            {
                exit(10)
            }
        } else {
            msg = result.unwrap_or_else(|_| exit(11))
        }
    }
    let out = Receive
        .medium(h, until, &[], &mut data)
        .unwrap_or_else(|_| exit(12));
    if out[..5] != [1024, 0, 0, 0, 0xbad6e]
        || data != [0xaa; 1024]
        || Reply.medium(out[5], 0, b"abc", &mut []) != Ok([0; 6])
    {
        exit(13)
    }
    if Receive.medium(h, until, &[], &mut data[..2]) != Err(Error::Invalid.into())
        || data != [0xaa; 1024]
    {
        exit(14)
    }
    if Receive.short(h, FOREVER, [0; 4]) != Err(Error::PeerGone.into()) {
        exit(15)
    }
    exit(0x73)
}
