//! What a character's body is made of. `rig.rs` builds it and the default
//! scripts in core pick their Animate slots by it, so it lives below both.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RigType {
    /// Six blocks. Not made any more: places from before bring their own.
    R6,
    /// Fifteen parts on Motor6Ds. Not made any more either.
    R15,
    /// The player (character.rs): one body skinned to a skeleton of Bones.
    Skinned,
}
