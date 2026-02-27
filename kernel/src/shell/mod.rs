// shell/mod.rs - Couche 10: Cognitive Shell (Asynchronous REPL)
//
// The Shell runs as a kernel thread ("Cognitive_Shell") and provides:
//   - An interactive REPL with prompt "ACHA>"
//   - Non-blocking keyboard buffer consumption (hlt when idle)
//   - Visual editing (Backspace erases character on screen + in buffer)
//   - Natural language intent recognition via Semantic Mapper
//   - Publishing recognized intents to the Cognitive Bus (Couche 3)
//   - Listening for Orchestrator responses on the Cognitive Bus
//
// Architecture:
//   Shell Loop -> Keyboard Buffer -> Line Buffer -> Semantic Mapper
//              -> Cognitive Bus -> Orchestrator -> Shell (display response)

pub mod semantic;

use alloc::string::String;
use crate::vga::{VGA, VGA_BUFFER, VGA_WIDTH};

use crate::drivers::keyboard;
use crate::ipc;

const SHELL_PROMPT: &str = "ACHA> ";

/// VGA color for shell prompt (green on black)
const PROMPT_COLOR: u8 = 0x0A;
/// VGA color for user input (white on black)
const INPUT_COLOR: u8 = 0x0F;
/// VGA color for system messages (cyan on black)
const SYSTEM_COLOR: u8 = 0x0B;
/// VGA color for error messages (red on black)
const ERROR_COLOR: u8 = 0x0C;

/// Maximum line length for user input
const MAX_LINE_LENGTH: usize = 200;

/// Intent IDs for the Cognitive Bus
pub const INTENT_SYSTEM_STATUS: u32 = 0x1001;
pub const INTENT_LIST_PROCESSES: u32 = 0x1002;
pub const INTENT_CLEAR_SCREEN: u32 = 0x1003;
pub const INTENT_HELP: u32 = 0x1004;
pub const INTENT_MEMORY_INFO: u32 = 0x1005;
pub const INTENT_BUS_STATUS: u32 = 0x1006;

/// Write a string to VGA with a specific color
fn vga_write_colored(s: &str, color: u8) {
    let mut vga = VGA.lock();
    let saved_color = vga.color;
    vga.color = color;
    vga.write_str(s);
    vga.color = saved_color;
}

/// Write a string to VGA with default color
fn vga_write(s: &str) {
    VGA.lock().write_str(s);
}

/// Display the shell prompt
fn display_prompt() {
    vga_write_colored(SHELL_PROMPT, PROMPT_COLOR);
}

/// Handle Backspace: erase last character from VGA and line buffer
fn handle_backspace(line: &mut String) {
    if !line.is_empty() {
        line.pop();
        // Visual: move cursor back, write space, move back again
        let mut vga = VGA.lock();
        if vga.col > 0 {
            vga.col -= 1;
        } else if vga.row > 0 {
            vga.row -= 1;
            vga.col = VGA_WIDTH - 1;
        }
        let offset = (vga.row * VGA_WIDTH + vga.col) * 2;
        unsafe {
            core::ptr::write_volatile(VGA_BUFFER.add(offset), b' ');
            core::ptr::write_volatile(VGA_BUFFER.add(offset + 1), INPUT_COLOR);
        }
    }
}

/// Process a completed line: parse intent and publish to Cognitive Bus
fn process_line(line: &str) {
    if line.is_empty() {
        return;
    }

    // Log to serial for debugging
    crate::serial_write("[SHELL] Input received: \"");
    crate::serial_write(line);
    crate::serial_write("\"\n");

    // Run semantic matching
    match semantic::compute_similarity(line) {
        Some(intent_msg) => {
            // Log the recognized intent
            let mut s = arrayvec::ArrayString::<256>::new();
            let _ = core::fmt::Write::write_fmt(&mut s,
                format_args!("[SHELL] Intent recognized: 0x{:04x} (score matched)\n", intent_msg.intent_id));
            crate::serial_write(s.as_str());

            // Display feedback on VGA
            vga_write_colored("[OK] Intent recognized -> Publishing to Cognitive Bus\n", SYSTEM_COLOR);

            // Publish to Cognitive Bus
            match ipc::bus::publish(intent_msg) {
                Ok(()) => {
                    crate::serial_write("[SHELL] Intent published to Cognitive Bus\n");
                }
                Err(e) => {
                    let mut s = arrayvec::ArrayString::<128>::new();
                    let _ = core::fmt::Write::write_fmt(&mut s,
                        format_args!("[SHELL] Bus publish error: {}\n", e));
                    crate::serial_write(s.as_str());
                    vga_write_colored("[ERR] Bus full\n", ERROR_COLOR);
                }
            }

            // Immediately handle the intent locally (since we don't have a
            // separate Orchestrator thread yet, the Shell acts as its own consumer)
            handle_intent(intent_msg.intent_id);
        }
        None => {
            crate::serial_write("[SHELL] No intent matched for input\n");
            vga_write_colored("  Intention non reconnue / Intent unrecognized\n", ERROR_COLOR);
        }
    }
}

/// Handle a recognized intent by producing the appropriate output
fn handle_intent(intent_id: u32) {
    match intent_id {
        INTENT_SYSTEM_STATUS => display_system_status(),
        INTENT_LIST_PROCESSES => display_process_list(),
        INTENT_CLEAR_SCREEN => clear_screen(),
        INTENT_HELP => display_help(),
        INTENT_MEMORY_INFO => display_memory_info(),
        INTENT_BUS_STATUS => display_bus_status(),
        _ => {
            vga_write_colored("  [WARN] Unknown intent handler\n", ERROR_COLOR);
        }
    }
}

/// Display system status (responds to "status", "etat", "info")
fn display_system_status() {
    vga_write_colored("  === AETHERION SYSTEM STATUS ===\n", SYSTEM_COLOR);

    let mut s = arrayvec::ArrayString::<256>::new();
    let _ = core::fmt::Write::write_fmt(&mut s,
        format_args!("  Kernel: AetherionOS v1.0.0-couche10\n"));
    vga_write_colored(s.as_str(), SYSTEM_COLOR);

    let sm = crate::scheduler::metrics();
    s.clear();
    let _ = core::fmt::Write::write_fmt(&mut s,
        format_args!("  Scheduler: {} ticks, {} switches, PID={}\n",
            sm.total_ticks, sm.context_switches, sm.current_pid));
    vga_write_colored(s.as_str(), SYSTEM_COLOR);

    s.clear();
    let _ = core::fmt::Write::write_fmt(&mut s,
        format_args!("  Processes: {} active\n", crate::process::active_count()));
    vga_write_colored(s.as_str(), SYSTEM_COLOR);

    s.clear();
    let _ = core::fmt::Write::write_fmt(&mut s,
        format_args!("  Cognitive Bus: {}/{} messages\n",
            ipc::bus::len(), ipc::bus::capacity()));
    vga_write_colored(s.as_str(), SYSTEM_COLOR);

    s.clear();
    let _ = core::fmt::Write::write_fmt(&mut s,
        format_args!("  Aging boosts: {}\n", sm.aging_boosts));
    vga_write_colored(s.as_str(), SYSTEM_COLOR);

    // Log to serial as well
    crate::serial_write("[SHELL] SystemStatus displayed\n");
    let mut ss = arrayvec::ArrayString::<256>::new();
    let _ = core::fmt::Write::write_fmt(&mut ss,
        format_args!("[METRICS] Scheduler: ticks={}, switches={}, pid={}, aging={}\n",
            sm.total_ticks, sm.context_switches, sm.current_pid, sm.aging_boosts));
    crate::serial_write(ss.as_str());
    ss.clear();
    let _ = core::fmt::Write::write_fmt(&mut ss,
        format_args!("[METRICS] Processes: {} active, Bus: {}/{}\n",
            crate::process::active_count(), ipc::bus::len(), ipc::bus::capacity()));
    crate::serial_write(ss.as_str());
}

/// Display process list
fn display_process_list() {
    vga_write_colored("  === PROCESS LIST ===\n", SYSTEM_COLOR);
    let pids = crate::process::list_active_pids();
    for pid in &pids {
        if let Some(info) = crate::process::get_info(*pid) {
            let mut s = arrayvec::ArrayString::<256>::new();
            let _ = core::fmt::Write::write_fmt(&mut s,
                format_args!("  {}\n", info));
            vga_write_colored(s.as_str(), SYSTEM_COLOR);
        }
    }
    let mut s = arrayvec::ArrayString::<64>::new();
    let _ = core::fmt::Write::write_fmt(&mut s,
        format_args!("  Total: {} processes\n", pids.len()));
    vga_write_colored(s.as_str(), SYSTEM_COLOR);
    crate::serial_write("[SHELL] ProcessList displayed\n");
}

/// Clear the VGA screen
fn clear_screen() {
    VGA.lock().clear();
    vga_write_colored("[AETHERION] Screen cleared\n", SYSTEM_COLOR);
    crate::serial_write("[SHELL] ClearScreen executed\n");
}

/// Display help information
fn display_help() {
    vga_write_colored("  === ACHA COGNITIVE SHELL - HELP ===\n", SYSTEM_COLOR);
    vga_write_colored("  Bilingual commands (FR/EN):\n", SYSTEM_COLOR);
    vga_write_colored("    status / etat / info    -> System status\n", INPUT_COLOR);
    vga_write_colored("    process / tache / task  -> List processes\n", INPUT_COLOR);
    vga_write_colored("    clear / nettoyer        -> Clear screen\n", INPUT_COLOR);
    vga_write_colored("    help / aide             -> This help\n", INPUT_COLOR);
    vga_write_colored("    memory / memoire        -> Memory info\n", INPUT_COLOR);
    vga_write_colored("    bus / ipc               -> Bus status\n", INPUT_COLOR);
    crate::serial_write("[SHELL] Help displayed\n");
}

/// Display memory information
fn display_memory_info() {
    vga_write_colored("  === MEMORY INFO ===\n", SYSTEM_COLOR);
    let mut s = arrayvec::ArrayString::<128>::new();
    let _ = core::fmt::Write::write_fmt(&mut s,
        format_args!("  Heap: {} KB allocated\n", crate::memory::heap::HEAP_SIZE / 1024));
    vga_write_colored(s.as_str(), SYSTEM_COLOR);
    crate::serial_write("[SHELL] MemoryInfo displayed\n");
}

/// Display Cognitive Bus status
fn display_bus_status() {
    vga_write_colored("  === COGNITIVE BUS STATUS ===\n", SYSTEM_COLOR);
    let mut s = arrayvec::ArrayString::<128>::new();
    let _ = core::fmt::Write::write_fmt(&mut s,
        format_args!("  Messages: {}/{}\n", ipc::bus::len(), ipc::bus::capacity()));
    vga_write_colored(s.as_str(), SYSTEM_COLOR);
    s.clear();
    let _ = core::fmt::Write::write_fmt(&mut s,
        format_args!("  Empty: {}\n", ipc::bus::is_empty()));
    vga_write_colored(s.as_str(), SYSTEM_COLOR);
    crate::serial_write("[SHELL] BusStatus displayed\n");
}

/// Check the Cognitive Bus for responses from the Orchestrator
/// and display them on screen.
fn poll_bus_responses() {
    // Try to consume messages directed to the Shell (ComponentId not yet defined
    // for Shell, so we consume broadcast or orchestrator responses)
    // For now, we drain any message as a demonstration
    while let Ok(msg) = ipc::bus::consume() {
        let mut s = arrayvec::ArrayString::<256>::new();
        let _ = core::fmt::Write::write_fmt(&mut s,
            format_args!("[BUS] {} -> {} intent=0x{:04x}\n",
                msg.source, msg.destination, msg.intent_id));
        crate::serial_write(s.as_str());
    }
}

/// Simulate keyboard input for testing purposes.
/// Pushes ASCII characters directly into the keyboard buffer.
pub fn simulate_input(text: &str) {
    for byte in text.bytes() {
        // Push ASCII directly via the keyboard driver's process path
        // For simulation, we push directly as ASCII characters
        crate::drivers::keyboard::push_char(byte);
    }
    // Push Enter to trigger line processing
    crate::drivers::keyboard::push_char(crate::drivers::keyboard::KEY_ENTER);
}

/// Main entry point for the Cognitive Shell.
/// Called from kernel_main after all subsystems are initialized.
///
/// This function runs the shell REPL loop:
///   1. Display prompt ACHA>
///   2. Read keyboard buffer (non-blocking, hlt when empty)
///   3. On Enter: parse line through Semantic Mapper
///   4. Publish recognized intents to Cognitive Bus
///   5. Poll bus for responses and display them
pub fn run_shell() -> ! {
    crate::serial_write("\n[SHELL] Cognitive Shell starting...\n");
    crate::serial_write("[SHELL] Bilingual Semantic Mapper loaded (FR/EN)\n");
    crate::serial_write("[SHELL] Intent templates registered: ");
    let mut s = arrayvec::ArrayString::<16>::new();
    let _ = core::fmt::Write::write_fmt(&mut s,
        format_args!("{}\n", semantic::template_count()));
    crate::serial_write(s.as_str());

    // Clear screen and display welcome banner
    {
        let mut vga = VGA.lock();
        vga.clear();
        vga.color = SYSTEM_COLOR;
        vga.write_str("=== AETHERION COGNITIVE SHELL v1.0 ===\n");
        vga.write_str("Bilingual Interface (FR/EN) | Type 'aide' or 'help'\n\n");
        vga.color = INPUT_COLOR;
    }

    // Display initial prompt
    display_prompt();

    // Line buffer for current input
    let mut line = String::with_capacity(MAX_LINE_LENGTH);

    // Shell REPL loop
    loop {
        // Poll bus for incoming messages (non-blocking)
        poll_bus_responses();

        // Try to read a character from keyboard buffer
        match keyboard::try_read_char() {
            Some(keyboard::KEY_ENTER) => {
                // Newline on screen
                vga_write("\n");

                // Process the line through semantic mapper
                process_line(line.as_str());

                // Clear line buffer
                line.clear();

                // Display next prompt
                display_prompt();
            }
            Some(keyboard::KEY_BACKSPACE) => {
                handle_backspace(&mut line);
            }
            Some(keyboard::KEY_TAB) => {
                // Tab inserts spaces
                if line.len() + 4 <= MAX_LINE_LENGTH {
                    line.push_str("    ");
                    vga_write_colored("    ", INPUT_COLOR);
                }
            }
            Some(keyboard::KEY_ESCAPE) => {
                // Clear current line
                while !line.is_empty() {
                    handle_backspace(&mut line);
                }
            }
            Some(ch) => {
                // Regular character
                if line.len() < MAX_LINE_LENGTH {
                    line.push(ch as char);
                    // Echo to VGA
                    let s = [ch];
                    if let Ok(c) = core::str::from_utf8(&s) {
                        vga_write_colored(c, INPUT_COLOR);
                    }
                }
            }
            None => {
                // No key available — sleep CPU until next interrupt
                // This is the non-blocking idle: we halt, and the PIT timer
                // or keyboard IRQ will wake us up.
                x86_64::instructions::hlt();
            }
        }
    }
}

/// Non-blocking shell tick: process one character if available.
/// Alternative entry point when the shell runs inside the scheduler
/// instead of a dedicated loop.
pub fn shell_tick() -> bool {
    // Returns true if a character was processed
    keyboard::try_read_char().is_some()
}

/// Initialize the shell module
pub fn init() {
    // Register intent templates
    semantic::init();
    crate::serial_write("[SHELL] Cognitive Shell module initialized\n");
}

/// Simulate a test sequence: inject text and process it.
/// Used for automated testing in QEMU.
pub fn simulate_and_process(text: &str) {
    crate::serial_write("[SHELL-TEST] Simulating input: \"");
    crate::serial_write(text);
    crate::serial_write("\"\n");

    // Process the text directly through the semantic mapper
    process_line(text);
}
