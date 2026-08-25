//! The floppy subsystem: drives, and the controller that reads them.

pub mod drive;

pub use drive::{
    Drive, DriveSpec, CYCLES_PER_BYTE_FM, CYCLES_PER_BYTE_MFM, CYCLES_PER_REVOLUTION,
    INDEX_PULSE_CYCLES,
};
