//! The ACME assembler family for Lang198x.
//!
//! [`parse`] reads a program into a syntax tree, with what is wrong in it. [`ast`] has a
//! typed view of each part. The tree holds one file, exactly as written: no macro, loop or
//! `!source` is followed. [`evaluate`] works out the [`Value`] of an expression in the tree.
//!
//! ```
//! use lang198x_acme::{Profile, parse};
//!
//! let found = parse("loop dex\n bne loop, x\n", Profile::ACME_0_97)?;
//! assert_eq!(found.tree().text(), "loop dex\n bne loop, x\n");
//! assert_eq!(
//!     found.diagnostics()[0].message(),
//!     "Expected the end of the statement, but found `,`"
//! );
//! # Ok::<(), lang198x_acme::ParseError>(())
//! ```

pub mod ast;
mod evaluate;
mod instructions;
pub mod kinds;
mod parser;
mod profile;
mod pseudo_ops;
pub mod run;
pub mod value;

pub use evaluate::{Context, Evaluation, NoPseudopc, Warning, evaluate};
pub use instructions::Mode;
/// The shared syntax layer that this crate builds on, for its tree and diagnostics.
pub use lang198x_syntax as syntax;
pub use parser::{ParseError, parse};
pub use profile::{Cpu, Profile};
pub use pseudo_ops::{functions, pseudo_ops};
pub use value::Value;
