//! Paired capability moves. Exclusive dispatcher access covers reservation,
//! payload delivery, source removal and publication in the receive result.
use super::*;

pub(super) type Offers = [Option<(CapId, u64)>; 2];
pub(super) type Pins = [Option<LineageHold>; 2];

pub(super) fn snapshot<H: Platform>(
    vm: &mut Memory<'_, H>,
    c: &Caller<'_>,
    address: u64,
    count: u8,
) -> Checked<Offers> {
    let mut offers = [None; 2];
    if count == 0 {
        return Ok(offers);
    }
    let mut b = [0u8; 32];
    let used = b.get_mut(..usize::from(count) * 16).ok_or(Error::Invalid)?;
    vm.copy(c.budget(), c.space(), address + 16, Buffer::FromUser(used))?;
    for (slot, words) in offers.iter_mut().zip(used.as_chunks::<16>().0) {
        let word = |b: &[u8]| {
            b.try_into()
                .map(u64::from_le_bytes)
                .map_err(|_| Error::Invalid)
        };
        *slot = Some((word(&words[..8])?.try_into()?, word(&words[8..])?));
    }
    if offers[1].is_some() && offers[0].map(|v| v.0) == offers[1].map(|v| v.0) {
        return Err(Error::Invalid);
    }
    Ok(offers)
}
pub(super) fn validate<H: Platform>(
    caps: &mut Caps<'_, H>,
    owner: usize,
    offers: &Offers,
) -> Checked<()> {
    for &(h, bits) in offers.iter().flatten() {
        let cap = caps.inspect(owner, h)?;
        let kind = cap.object.kind();
        if !matches!(kind, Kind::Vmo | Kind::Endpoint | Kind::Event) || bits == 0 {
            return Err(Error::Denied);
        }
        cap.rights
            .require(Rights::GRANT | Rights::decode(kind, bits)?)?;
        if kind == Kind::Vmo
            && bits & Rights::WRITE.bits() != 0
            && caps.store_mut().vm.query(cap.object)?.1
        {
            return Err(Error::Denied);
        }
    }
    Ok(())
}
pub(super) fn release<H: Platform>(caps: &mut Caps<'_, H>, pins: Pins) {
    for hold in pins.into_iter().flatten() {
        events::unpin(caps, Some(hold))
    }
}
pub(super) fn pin<H: Platform>(
    caps: &mut Caps<'_, H>,
    owner: usize,
    offers: &Offers,
) -> Checked<Pins> {
    let mut pins = [None, None];
    for (i, &(h, _)) in offers.iter().flatten().enumerate() {
        match events::pin(caps, owner, h) {
            Ok(hold) => pins[i] = Some(hold),
            Err(e) => {
                release(caps, pins);
                return Err(e);
            }
        }
    }
    Ok(pins)
}
impl Message {
    pub(super) fn commit<'a, H: Platform>(
        &self,
        caps: &mut Caps<'a, H>,
        owner: usize,
        active: Space,
        to: &Caller<'a>,
        dest: Option<PageInfo>,
        src: &[u8; MAX],
    ) -> Checked<Words> {
        if !self.fits(dest) {
            return Err(Error::Invalid);
        }
        if self.offers[0].is_none() {
            return self.deliver(&mut caps.store_mut().vm, active, to, dest, src);
        }
        if owner == to.owner() {
            return Err(Error::Denied);
        }
        // The request path just validated the waiting sender. The reply
        // path validates its synchronous snapshot before token lookup.
        let mut slots = [None; 2];
        let result = (|| {
            for (i, &(id, bits)) in self.offers.iter().flatten().enumerate() {
                let kind = caps.inspect(owner, id)?.object.kind();
                slots[i] = Some(caps.stage_move(
                    owner,
                    to.owner(),
                    to.budget(),
                    id,
                    Rights::decode(kind, bits)?,
                )?);
            }
            self.deliver(&mut caps.store_mut().vm, active, to, dest, src)
        })();
        let mut out = match result {
            Ok(out) => out,
            Err(e) => {
                // The handles are still private. No user code or other
                // dispatch can observe provisional entries on this BSP.
                for h in slots.into_iter().flatten() {
                    caps.close(to.owner(), h)?;
                }
                return Err(e);
            }
        };
        // All potentially failing allocations and copies preceded commit.
        // Sources were distinct, live and rechecked under exclusive access.
        for (id, _) in self.offers.into_iter().flatten() {
            caps.close(owner, id)?;
        }
        for (i, h) in slots.into_iter().flatten().enumerate() {
            out[1] += 1;
            out[i + 2] = h.raw();
        }
        Ok(out)
    }
}
