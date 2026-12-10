//! Komplete Kontrol models recognized by Fast Forward.

/// Native Instruments' USB vendor ID.
pub const VENDOR_ID: u16 = 0x17cc;

/// A Komplete Kontrol keyboard covered by the udev rule.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum Model {
    /// Komplete Kontrol M32.
    M32 = 0x1860,
    /// Komplete Kontrol A25.
    A25 = 0x1730,
    /// Komplete Kontrol A49.
    A49 = 0x1740,
    /// Komplete Kontrol A61.
    A61 = 0x1750,
}

impl Model {
    /// The keyboard's USB product ID.
    pub const fn product_id(self) -> u16 {
        self as u16
    }

    /// Look up a product ID from a Native Instruments device.
    pub fn from_product_id(id: u16) -> Option<Self> {
        [Self::M32, Self::A25, Self::A49, Self::A61]
            .into_iter()
            .find(|model| model.product_id() == id)
    }

    /// The short model name printed on the keyboard.
    pub const fn name(self) -> &'static str {
        match self {
            Self::M32 => "M32",
            Self::A25 => "A25",
            Self::A49 => "A49",
            Self::A61 => "A61",
        }
    }

    /// Whether the protocol has been checked on this hardware.
    pub const fn verified(self) -> bool {
        matches!(self, Self::M32)
    }
}
