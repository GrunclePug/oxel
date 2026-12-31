// Words of a record. A colour and a normal. Cutouts have their place on a page too, and solid
// trunks all that tells how their bark goes over from the foot to the stem.
fn record_words(key:u32)->u32 {
    if (key&1u)!=0u { return 10u; }
    return select(2u,5u,(key&0x400000u)!=0u);
}
