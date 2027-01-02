#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Rgb(pub u8, pub u8, pub u8);

pub(super) const BG_WINDOW: Rgb = Rgb(29, 29, 28);
pub(super) const BG_PANEL: Rgb = Rgb(35, 35, 33);
pub(super) const BG_LOG: Rgb = Rgb(20, 20, 19);
pub(super) const BG_BTN_SEC: Rgb = Rgb(44, 44, 41);
pub(super) const BG_BTN_SEC_FOCUS: Rgb = Rgb(62, 60, 55);
pub(super) const BG_OPT_FOCUS: Rgb = Rgb(48, 45, 39);
pub(super) const BG_TAB_ACTIVE: Rgb = Rgb(68, 56, 38);

pub(super) const BORDER_SUBTLE: Rgb = Rgb(68, 68, 64);
pub(super) const BORDER_BTN_SEC: Rgb = Rgb(96, 95, 90);

pub(super) const TEXT_PRIMARY: Rgb = Rgb(225, 223, 216);
pub(super) const TEXT_MUTED: Rgb = Rgb(148, 146, 140);
pub(super) const TEXT_DIM: Rgb = Rgb(112, 110, 104);

pub(super) const STATUS_OK: Rgb = Rgb(127, 184, 110);
pub(super) const STATUS_ERR: Rgb = Rgb(214, 108, 94);
pub(super) const STATUS_WARN: Rgb = Rgb(216, 168, 78);

pub(super) const AMBER_FILL: Rgb = Rgb(220, 125, 22);
pub(super) const AMBER_FOCUS: Rgb = Rgb(240, 150, 44);
pub(super) const AMBER_DISABLED: Rgb = Rgb(92, 68, 40);
pub(super) const AMBER_TEXT: Rgb = Rgb(22, 18, 14);
