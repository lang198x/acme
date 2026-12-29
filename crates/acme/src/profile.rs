//! The version of ACME, and the processor it assembles for.

/// The rules to read a program by.
///
/// ```
/// use lang198x_acme::{Cpu, Profile};
///
/// let profile = Profile::ACME_0_97.with_cpu(Cpu::W65816);
/// assert_eq!(profile.cpu(), Cpu::W65816);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Profile {
    cpu: Cpu,
}

impl Profile {
    /// ACME 0.97, at revision 448 of its repository, with its default options.
    pub const ACME_0_97: Self = Self { cpu: Cpu::Mos6502 };

    /// Starts the program with another processor, as ACME's `--cpu` option does. `!cpu`
    /// in the program can still change it.
    #[must_use]
    pub const fn with_cpu(self, cpu: Cpu) -> Self {
        Self { cpu }
    }

    /// Returns the processor that the program starts with.
    #[must_use]
    pub const fn cpu(self) -> Cpu {
        self.cpu
    }
}

macro_rules! cpus {
    ($($(#[$doc:meta])* $variant:ident = $name:literal,)*) => {
        /// A processor that ACME assembles for.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum Cpu {
            $($(#[$doc])* $variant,)*
        }

        impl Cpu {
            /// Every processor.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// Returns the name that `!cpu` uses.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }
        }
    };
}

// The instruction table numbers the processors in this order.
cpus! {
    /// The 6502, with only its documented instructions. ACME starts with this one.
    Mos6502 = "6502",
    /// The original 6502, with its undocumented instructions. `6510` is the same.
    Nmos6502 = "nmos6502",
    /// The C64DTV2, a C64 in a joystick.
    C64Dtv2 = "c64dtv2",
    /// The 65C02.
    Cmos65C02 = "65c02",
    /// Rockwell's 65C02, with instructions for single bits.
    R65C02 = "r65c02",
    /// WDC's 65C02, which adds `stp` and `wai` to Rockwell's.
    W65C02 = "w65c02",
    /// The 65816 of the Super NES and the Apple IIGS.
    W65816 = "65816",
    /// Commodore's 65CE02.
    Csg65CE02 = "65ce02",
    /// Commodore's 4502, from the C65.
    Csg4502 = "4502",
    /// The MEGA65's processor.
    Mega65 = "m65",
}

impl Cpu {
    /// Finds a processor by the name that `!cpu` uses. Capital letters do not matter.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        if name == "6510" {
            return Some(Self::Nmos6502);
        }
        Self::ALL
            .iter()
            .copied()
            .find(|cpu| cpu.name().eq_ignore_ascii_case(name))
    }

    /// Returns whether the processor has registers that can be 16 bits wide.
    pub(crate) const fn has_long_registers(self) -> bool {
        matches!(self, Self::W65816)
    }
}
