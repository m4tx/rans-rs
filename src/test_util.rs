pub(crate) fn xorshift_seq<const N: usize>(mut state: u32, alphabet_size: u8) -> [u8; N] {
    let mut seq = [0u8; N];
    for slot in &mut seq {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *slot = u8::try_from(state % u32::from(alphabet_size)).unwrap();
    }
    seq
}
