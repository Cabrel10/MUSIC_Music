// vga.rs - VGA Text Buffer for AetherionOS
//
// Provides a global VGA text buffer for screen output.
// Used by the Cognitive Shell (Couche 10) and boot sequence.

use lazy_static::lazy_static;
use spin::Mutex;

// VGA text buffer constants
pub const VGA_BUFFER: *mut u8 = 0xb8000 as *mut u8;
pub const VGA_WIDTH: usize = 80;
pub const VGA_HEIGHT: usize = 25;

pub struct VgaBuffer {
    pub row: usize,
    pub col: usize,
    pub color: u8,
}

impl VgaBuffer {
    pub const fn new() -> Self {
        VgaBuffer { row: 0, col: 0, color: 0x0F }
    }

    pub fn clear(&mut self) {
        unsafe {
            for i in 0..(VGA_WIDTH * VGA_HEIGHT) {
                let offset = i * 2;
                core::ptr::write_volatile(VGA_BUFFER.add(offset), b' ');
                core::ptr::write_volatile(VGA_BUFFER.add(offset + 1), 0x07);
            }
        }
        self.row = 0;
        self.col = 0;
    }

    pub fn write_byte(&mut self, byte: u8) {
        match byte {
            b'\n' => { self.row += 1; self.col = 0; }
            b'\r' => { self.col = 0; }
            _ => {
                if self.row >= VGA_HEIGHT {
                    self.scroll();
                    self.row = VGA_HEIGHT - 1;
                    self.col = 0;
                }
                let offset = (self.row * VGA_WIDTH + self.col) * 2;
                unsafe {
                    core::ptr::write_volatile(VGA_BUFFER.add(offset), byte);
                    core::ptr::write_volatile(VGA_BUFFER.add(offset + 1), self.color);
                }
                self.col += 1;
                if self.col >= VGA_WIDTH { self.col = 0; self.row += 1; }
            }
        }
    }

    pub fn write_str(&mut self, s: &str) {
        for byte in s.bytes() { self.write_byte(byte); }
    }

    pub fn scroll(&mut self) {
        unsafe {
            for row in 1..VGA_HEIGHT {
                for col in 0..VGA_WIDTH {
                    let src = (row * VGA_WIDTH + col) * 2;
                    let dst = ((row - 1) * VGA_WIDTH + col) * 2;
                    let ch = core::ptr::read_volatile(VGA_BUFFER.add(src));
                    let at = core::ptr::read_volatile(VGA_BUFFER.add(src + 1));
                    core::ptr::write_volatile(VGA_BUFFER.add(dst), ch);
                    core::ptr::write_volatile(VGA_BUFFER.add(dst + 1), at);
                }
            }
            for col in 0..VGA_WIDTH {
                let offset = ((VGA_HEIGHT - 1) * VGA_WIDTH + col) * 2;
                core::ptr::write_volatile(VGA_BUFFER.add(offset), b' ');
                core::ptr::write_volatile(VGA_BUFFER.add(offset + 1), 0x07);
            }
        }
    }
}

lazy_static! {
    pub static ref VGA: Mutex<VgaBuffer> = Mutex::new(VgaBuffer::new());
}
