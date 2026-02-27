// drivers/keyboard.rs - PS/2 Keyboard Driver (Couche 10)
//
// Translates PS/2 Set 1 scancodes to ASCII characters.
// Implements a lock-free circular buffer (crossbeam ArrayQueue<u8>)
// for storing typed characters, consumed by the Cognitive Shell.
//
// Features:
//   - Scancode Set 1 decoding (make/break codes)
//   - Shift state machine (LShift 0x2A, RShift 0x36)
//   - Backspace (0x0E), Enter (0x1C), Space (0x39)
//   - Escape (0x01), Tab (0x0F)
//   - Special byte 0xFE for Backspace, 0xFF for Enter in buffer

use crossbeam_queue::ArrayQueue;
use lazy_static::lazy_static;
use core::sync::atomic::{AtomicBool, Ordering};

/// Size of the keyboard character buffer (circular, lock-free)
const KEYBOARD_BUFFER_SIZE: usize = 256;

/// Special sentinel bytes pushed into the buffer for control keys
pub const KEY_ENTER: u8 = 0xFF;
pub const KEY_BACKSPACE: u8 = 0xFE;
pub const KEY_TAB: u8 = 0xFD;
pub const KEY_ESCAPE: u8 = 0xFC;

lazy_static! {
    /// Global lock-free keyboard buffer: ISR pushes ASCII, Shell pops.
    /// ArrayQueue is interrupt-safe (no Mutex needed in IRQ context).
    static ref KEYBOARD_BUFFER: ArrayQueue<u8> = ArrayQueue::new(KEYBOARD_BUFFER_SIZE);
}

/// Shift key state (atomic for IRQ-safety)
static LEFT_SHIFT_PRESSED: AtomicBool = AtomicBool::new(false);
static RIGHT_SHIFT_PRESSED: AtomicBool = AtomicBool::new(false);
/// Caps Lock toggled state
static CAPS_LOCK_ON: AtomicBool = AtomicBool::new(false);

/// Check if either Shift key is currently held
#[inline]
fn is_shift_active() -> bool {
    LEFT_SHIFT_PRESSED.load(Ordering::Relaxed) || RIGHT_SHIFT_PRESSED.load(Ordering::Relaxed)
}

/// PS/2 Scancode Set 1 -> ASCII mapping (lowercase, unshifted)
/// Index = scancode, Value = ASCII (0 = unmapped)
static SCANCODE_TO_ASCII: [u8; 128] = {
    let mut table = [0u8; 128];
    // Row 1: Esc, 1-9, 0, -, =, Backspace
    table[0x01] = 0; // Escape (handled separately)
    table[0x02] = b'1';
    table[0x03] = b'2';
    table[0x04] = b'3';
    table[0x05] = b'4';
    table[0x06] = b'5';
    table[0x07] = b'6';
    table[0x08] = b'7';
    table[0x09] = b'8';
    table[0x0A] = b'9';
    table[0x0B] = b'0';
    table[0x0C] = b'-';
    table[0x0D] = b'=';
    table[0x0E] = 0; // Backspace (handled separately)
    table[0x0F] = 0; // Tab (handled separately)
    // Row 2: Q-P
    table[0x10] = b'q';
    table[0x11] = b'w';
    table[0x12] = b'e';
    table[0x13] = b'r';
    table[0x14] = b't';
    table[0x15] = b'y';
    table[0x16] = b'u';
    table[0x17] = b'i';
    table[0x18] = b'o';
    table[0x19] = b'p';
    table[0x1A] = b'[';
    table[0x1B] = b']';
    table[0x1C] = 0; // Enter (handled separately)
    // Row 3: A-L
    table[0x1E] = b'a';
    table[0x1F] = b's';
    table[0x20] = b'd';
    table[0x21] = b'f';
    table[0x22] = b'g';
    table[0x23] = b'h';
    table[0x24] = b'j';
    table[0x25] = b'k';
    table[0x26] = b'l';
    table[0x27] = b';';
    table[0x28] = b'\'';
    table[0x29] = b'`';
    // Row 4: Z-M
    table[0x2B] = b'\\';
    table[0x2C] = b'z';
    table[0x2D] = b'x';
    table[0x2E] = b'c';
    table[0x2F] = b'v';
    table[0x30] = b'b';
    table[0x31] = b'n';
    table[0x32] = b'm';
    table[0x33] = b',';
    table[0x34] = b'.';
    table[0x35] = b'/';
    // Space
    table[0x39] = b' ';
    table
};

/// PS/2 Scancode Set 1 -> ASCII mapping (Shift-modified)
static SCANCODE_TO_ASCII_SHIFT: [u8; 128] = {
    let mut table = [0u8; 128];
    table[0x02] = b'!';
    table[0x03] = b'@';
    table[0x04] = b'#';
    table[0x05] = b'$';
    table[0x06] = b'%';
    table[0x07] = b'^';
    table[0x08] = b'&';
    table[0x09] = b'*';
    table[0x0A] = b'(';
    table[0x0B] = b')';
    table[0x0C] = b'_';
    table[0x0D] = b'+';
    table[0x10] = b'Q';
    table[0x11] = b'W';
    table[0x12] = b'E';
    table[0x13] = b'R';
    table[0x14] = b'T';
    table[0x15] = b'Y';
    table[0x16] = b'U';
    table[0x17] = b'I';
    table[0x18] = b'O';
    table[0x19] = b'P';
    table[0x1A] = b'{';
    table[0x1B] = b'}';
    table[0x1E] = b'A';
    table[0x1F] = b'S';
    table[0x20] = b'D';
    table[0x21] = b'F';
    table[0x22] = b'G';
    table[0x23] = b'H';
    table[0x24] = b'J';
    table[0x25] = b'K';
    table[0x26] = b'L';
    table[0x27] = b':';
    table[0x28] = b'"';
    table[0x29] = b'~';
    table[0x2B] = b'|';
    table[0x2C] = b'Z';
    table[0x2D] = b'X';
    table[0x2E] = b'C';
    table[0x2F] = b'V';
    table[0x30] = b'B';
    table[0x31] = b'N';
    table[0x32] = b'M';
    table[0x33] = b'<';
    table[0x34] = b'>';
    table[0x35] = b'?';
    table[0x39] = b' ';
    table
};

/// Process a raw PS/2 scancode from the keyboard IRQ handler.
/// Translates it to ASCII and pushes into the lock-free buffer.
///
/// Called from the interrupt handler (idt.rs keyboard_interrupt_handler).
/// Must be fast and lock-free — only atomic operations and ArrayQueue::push.
pub fn process_scancode(scancode: u8) {
    // Break code (key release) — bit 7 set
    if scancode & 0x80 != 0 {
        let make_code = scancode & 0x7F;
        match make_code {
            0x2A => LEFT_SHIFT_PRESSED.store(false, Ordering::Relaxed),  // LShift release
            0x36 => RIGHT_SHIFT_PRESSED.store(false, Ordering::Relaxed), // RShift release
            _ => {} // Ignore other break codes
        }
        return;
    }

    // Make code (key press)
    match scancode {
        0x2A => { LEFT_SHIFT_PRESSED.store(true, Ordering::Relaxed); return; }
        0x36 => { RIGHT_SHIFT_PRESSED.store(true, Ordering::Relaxed); return; }
        0x3A => {
            // Caps Lock toggle
            let current = CAPS_LOCK_ON.load(Ordering::Relaxed);
            CAPS_LOCK_ON.store(!current, Ordering::Relaxed);
            return;
        }
        0x1C => { let _ = KEYBOARD_BUFFER.push(KEY_ENTER); return; }
        0x0E => { let _ = KEYBOARD_BUFFER.push(KEY_BACKSPACE); return; }
        0x0F => { let _ = KEYBOARD_BUFFER.push(KEY_TAB); return; }
        0x01 => { let _ = KEYBOARD_BUFFER.push(KEY_ESCAPE); return; }
        _ => {}
    }

    // Regular character key
    if (scancode as usize) < 128 {
        let shifted = is_shift_active();
        let caps = CAPS_LOCK_ON.load(Ordering::Relaxed);

        let ascii = if shifted {
            SCANCODE_TO_ASCII_SHIFT[scancode as usize]
        } else {
            SCANCODE_TO_ASCII[scancode as usize]
        };

        if ascii != 0 {
            // Apply Caps Lock: toggle case for letters only
            let final_char = if caps && ascii.is_ascii_alphabetic() {
                if shifted {
                    ascii.to_ascii_lowercase()
                } else {
                    ascii.to_ascii_uppercase()
                }
            } else {
                ascii
            };
            let _ = KEYBOARD_BUFFER.push(final_char);
        }
    }
}

/// Try to read one character from the keyboard buffer.
/// Returns `None` if the buffer is empty (non-blocking).
pub fn try_read_char() -> Option<u8> {
    KEYBOARD_BUFFER.pop()
}

/// Check if the keyboard buffer has data available.
pub fn has_data() -> bool {
    !KEYBOARD_BUFFER.is_empty()
}

/// Get the current buffer length
pub fn buffer_len() -> usize {
    KEYBOARD_BUFFER.len()
}

/// Initialize the keyboard driver (nothing to do for PS/2, but log it)
pub fn init() {
    crate::serial_write("[KEYBOARD] PS/2 driver initialized (Scancode Set 1)\n");
    crate::serial_write("[KEYBOARD] Buffer: 256 entries (lock-free ArrayQueue)\n");
    crate::serial_write("[KEYBOARD] Shift, CapsLock, Backspace, Enter supported\n");
}

/// Push a character directly into the keyboard buffer.
/// Used for testing/simulation purposes (bypasses scancode translation).
pub fn push_char(ch: u8) {
    let _ = KEYBOARD_BUFFER.push(ch);
}
