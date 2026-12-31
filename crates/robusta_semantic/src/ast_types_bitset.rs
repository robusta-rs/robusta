// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_semantic/src/ast_types_bitset.rs

use std::num::NonZeroUsize;

use robusta_ast::AstType;

const USIZE_BITS: usize = usize::BITS as usize;

/// Number of `usize`s required for bit set which can represent all [`AstType`]s.
const NUM_USIZES: usize = AstType::COUNT.div_ceil(USIZE_BITS);

/// Bit set with a bit for each [`AstType`].
#[derive(Debug, Clone)]
pub struct AstTypesBitset([usize; NUM_USIZES]);

impl AstTypesBitset {
    /// Create empty [`AstTypesBitset`] with no bits set.
    pub const fn new() -> Self {
        Self([0; NUM_USIZES])
    }

    /// Create a new [`AstTypesBitset`] from a slice of [`AstType`].
    pub const fn from_types(types: &[AstType]) -> Self {
        let mut bitset = Self::new();
        let mut i = 0;
        while i < types.len() {
            bitset.set(types[i]);
            i += 1;
        }
        bitset
    }

    /// Returns `true` if bit is set for provided [`AstType`].
    pub const fn has(&self, ty: AstType) -> bool {
        let (index, mask) = Self::index_and_mask(ty);
        (self.0[index] & mask) != 0
    }

    /// Set bit for provided [`AstType`].
    pub const fn set(&mut self, ty: AstType) {
        let (index, mask) = Self::index_and_mask(ty);
        self.0[index] |= mask;
    }

    /// Get index and mask for an [`AstType`].
    /// Returned `index` is guaranteed not to be out of bounds of the array.
    const fn index_and_mask(ty: AstType) -> (usize, usize) {
        let n = ty as usize;
        let index = n / USIZE_BITS;
        let mask = 1usize << (n % USIZE_BITS);
        (index, mask)
    }

    /// Iterate over all `AstType`s that have their bit set in ascending numerical order.
    pub fn iter(&self) -> AstTypesIter<'_> {
        AstTypesIter {
            bitset: self,
            word_index: 0,
            current_word: if NUM_USIZES > 0 { self.0[0] } else { 0 },
        }
    }
}

/// Iterator over the set bits (as `AstType`s) contained in an `AstTypesBitset`.
pub struct AstTypesIter<'a> {
    bitset: &'a AstTypesBitset,
    word_index: usize,
    current_word: usize,
}

impl Iterator for AstTypesIter<'_> {
    type Item = AstType;

    fn next(&mut self) -> Option<Self::Item> {
        while self.current_word == 0 {
            let word_index = self.word_index + 1;
            // `==` would be sufficient, but `>=` should remove bounds check below
            if word_index >= self.bitset.0.len() {
                return None;
            }
            self.word_index = word_index;
            self.current_word = self.bitset.0[word_index];
        }
        // isolate lowest set bit
        // SAFETY: `self.current_word` cannot be 0 or we'd have already exited in the loop above
        let current_word = unsafe { NonZeroUsize::new_unchecked(self.current_word) };
        let tz = current_word.trailing_zeros() as usize;
        let global_bit_index = self.word_index * USIZE_BITS + tz;
        // clear that bit
        self.current_word &= self.current_word - 1;
        debug_assert!(global_bit_index < AstType::COUNT);
        // SAFETY: `global_bit_index` is `< AstType::COUNT`.
        // AstType is `#[repr(u8)]` and its discriminants are in the range 0..AstType::COUNT,
        // so any `u8` value that is `< AstType::COUNT` is a valid `AstType`.
        #[expect(clippy::cast_possible_truncation)]
        let ty = unsafe { std::mem::transmute::<u8, AstType>(global_bit_index as u8) };
        Some(ty)
    }
}

impl std::iter::FusedIterator for AstTypesIter<'_> {}

impl<'a> IntoIterator for &'a AstTypesBitset {
    type Item = AstType;
    type IntoIter = AstTypesIter<'a>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl Default for AstTypesBitset {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use robusta_ast::AstType;

    #[test]
    fn empty_bitset_has_no_bits() {
        let bs = AstTypesBitset::new();
        assert!(!bs.has(AstType::CompilationUnit));
    }

    #[test]
    fn iter_empty() {
        let bs = AstTypesBitset::new();
        assert_eq!(bs.iter().count(), 0);
    }

    #[test]
    fn iter_collects_set_bits_in_order() {
        let types = [AstType::CompilationUnit, AstType::RecordPattern, AstType::Annotation];
        let bs = AstTypesBitset::from_types(&types);
        let collected: Vec<AstType> = bs.iter().collect();
        assert_eq!(collected, types);
    }
}
