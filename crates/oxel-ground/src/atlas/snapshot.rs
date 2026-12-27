//! The order of sheets matters to both solvers. Indexes are derived in that order.
use super::*;
use crate::checkpoint::{fields, invalid};
use std::io;

// Each sheet vector follows its encoded metadata. Keep the same declaration
// for the direct writer, the reader and the deferred writer.
macro_rules! atlas_fields {
    ($([$($before:ident),+] $sheets:ident,)+ $($tail:ident),+ $(,)?) => {
        fields!(Atlas, $($($before,)+ $sheets,)+ $($tail),+);

        impl Atlas {
            pub(crate) fn freeze(
                &self, mut out: Vec<u8>,
            ) -> io::Result<impl Fn() -> io::Result<Vec<u8>> + Send + 'static + use<>> {
                $(
                    $(out = postcard::to_extend(&self.$before, out).map_err(invalid)?;)+
                    let $sheets = (std::mem::take(&mut out), self.$sheets.clone());
                )+
                $(out = postcard::to_extend(&self.$tail, out).map_err(invalid)?;)+
                let sleeping = self.sleeping()?;
                Ok(move || {
                    let mut bytes = Vec::new();
                    $(
                        bytes.extend_from_slice(&$sheets.0);
                        bytes = postcard::to_extend(&$sheets.1, bytes).map_err(invalid)?;
                    )+
                    bytes.extend_from_slice(&out);
                    postcard::to_extend(&sleeping, bytes).map_err(invalid)
                })
            }
        }
    };
}

atlas_fields!(
    [exact_retirement, snow_tracks, parked, climate] patches,
    [
        serial, geometry, refreshed, now, driver, travelling, centres, observers,
        focus, tide, replan, restless, water, water_reach, drifts, held, guests,
        dug, holders, floats, imprints, split
    ] leaves,
    weave, weather, damp, under_sky, soil
);

impl Atlas {
    pub(crate) fn write_sleeping(&self, out: Vec<u8>) -> io::Result<Vec<u8>> {
        postcard::to_extend(&self.sleeping()?, out).map_err(invalid)
    }
    pub(crate) fn read_sleeping(&mut self, input: &mut &[u8]) -> io::Result<()> {
        (self.dormant, self.reliefs) = crate::checkpoint::take(input)?;
        Ok(())
    }
    pub(crate) fn reindex(&mut self) -> io::Result<()> {
        if self.split.0 > leaf::Split::FINEST {
            return Err(invalid("ground refinement"));
        }
        for (i, t) in self.patches.iter().enumerate() {
            t.validate(None)?;
            if self.ids.insert(t.key, i).is_some() || self.dormant.get(&t.key).is_some() {
                return Err(invalid("duplicate ground sheet"));
            }
        }
        for (i, t) in self.leaves.iter().enumerate() {
            t.validate(Some(self.split))?;
            if self.leaf_ids.insert(t.key, i).is_some()
                || !self.ids.contains_key(&self.split.host(t.key))
            {
                return Err(invalid("invalid ground leaf"));
            }
        }
        Ok(())
    }
}

impl Patch {
    fn validate(&self, split: Option<leaf::Split>) -> io::Result<()> {
        if self.level > 3 || self.split != split || split.is_some() && self.level != 0 {
            return Err(invalid("ground sheet resolution"));
        }
        let count = self.n().pow(2);
        if self.data.len() != count
            || self.released.len() != count
            || self.snow_released.len() != count
            || self.slid.len() != count
            || !self.rubble.fits(count)
            || self.finer.len() != self.level
            || self.shapes.len() != self.level
            || self.above.len() != split.map_or(0, |s| s.across().pow(2))
            || self.finer.iter().enumerate().any(|(level, r)| {
                let n = SIDE >> level;
                r.pixels.len() != n * n || r.mean.len() != n * n / 4
            })
        {
            return Err(invalid("ground sheet dimensions"));
        }
        Ok(())
    }
}
