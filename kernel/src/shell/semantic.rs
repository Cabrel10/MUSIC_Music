// shell/semantic.rs - Couche 10: Bilingual Semantic Mapping Engine
//
// Implements intent recognition via keyword-based similarity scoring.
// This is a placeholder for a future NLP model (MiniLM-L6-v2 via candle).
//
// Architecture:
//   - IntentTemplate: defines trigger keywords in FR and EN
//   - compute_similarity(): scores input against all templates
//   - Returns an IntentMessage if score exceeds threshold
//
// Scoring algorithm (MVP):
//   For each template, count how many trigger words appear in the input.
//   Normalize by the number of triggers. If score > THRESHOLD, match.
//   Among matches, pick the highest-scoring template.
//
// TODO(future): Replace keyword matching with:
//   1. ONNX MiniLM-L6-v2 embedding via `candle` crate
//   2. Cosine similarity between input embedding and template embeddings
//   3. GPU-accelerated inference on VRAM (Couche 8)

use crate::ipc::{IntentMessage, ComponentId, Priority};

/// Similarity threshold: a single trigger match gives ~0.1 for typical templates.
/// Set to 0.08 to ensure single-word matches are recognized.
const MATCH_THRESHOLD: f32 = 0.08;

/// Intent template: defines a recognized intent with bilingual trigger keywords
#[derive(Debug, Clone, Copy)]
pub struct IntentTemplate {
    /// Unique intent identifier (maps to shell::INTENT_* constants)
    pub intent_id: u32,
    /// Priority level for the Cognitive Bus message
    pub priority: u8,
    /// French trigger keywords (lowercase)
    pub triggers_fr: &'static [&'static str],
    /// English trigger keywords (lowercase)
    pub triggers_en: &'static [&'static str],
    /// Human-readable intent name (for logging)
    pub name: &'static str,
}

/// Registry of all known intent templates
static INTENT_REGISTRY: &[IntentTemplate] = &[
    IntentTemplate {
        intent_id: super::INTENT_SYSTEM_STATUS,
        priority: 2,
        triggers_fr: &["etat", "statut", "systeme", "status", "info", "information", "diagnostic"],
        triggers_en: &["status", "state", "system", "info", "information", "diagnostic", "health"],
        name: "SystemStatus",
    },
    IntentTemplate {
        intent_id: super::INTENT_LIST_PROCESSES,
        priority: 1,
        triggers_fr: &["processus", "tache", "taches", "liste", "lister", "process"],
        triggers_en: &["process", "task", "tasks", "list", "processes", "ps", "jobs"],
        name: "ListProcesses",
    },
    IntentTemplate {
        intent_id: super::INTENT_CLEAR_SCREEN,
        priority: 0,
        triggers_fr: &["nettoyer", "effacer", "vider", "cls", "clear"],
        triggers_en: &["clear", "clean", "cls", "wipe", "reset"],
        name: "ClearScreen",
    },
    IntentTemplate {
        intent_id: super::INTENT_HELP,
        priority: 0,
        triggers_fr: &["aide", "aider", "commandes", "usage", "help"],
        triggers_en: &["help", "commands", "usage", "manual", "man"],
        name: "Help",
    },
    IntentTemplate {
        intent_id: super::INTENT_MEMORY_INFO,
        priority: 1,
        triggers_fr: &["memoire", "ram", "heap", "allocation", "mem"],
        triggers_en: &["memory", "ram", "heap", "allocation", "mem"],
        name: "MemoryInfo",
    },
    IntentTemplate {
        intent_id: super::INTENT_BUS_STATUS,
        priority: 1,
        triggers_fr: &["bus", "ipc", "messages", "file", "queue", "cognitif"],
        triggers_en: &["bus", "ipc", "messages", "queue", "cognitive"],
        name: "BusStatus",
    },
];

/// Compute similarity score between user input and an IntentTemplate.
///
/// Algorithm:
///   1. Tokenize input into lowercase words
///   2. For each trigger (FR + EN), check if any input word matches
///   3. Score = matched_triggers / total_triggers
///   4. Bonus: exact full-phrase match gets +0.5
///
/// Returns (score, intent_id) if score > 0.
fn score_template(input_lower: &str, template: &IntentTemplate) -> f32 {
    let total_triggers = template.triggers_fr.len() + template.triggers_en.len();
    if total_triggers == 0 {
        return 0.0;
    }

    let mut matched = 0u32;

    // Check French triggers
    for trigger in template.triggers_fr {
        if input_lower.contains(trigger) {
            matched += 1;
        }
    }

    // Check English triggers
    for trigger in template.triggers_en {
        if input_lower.contains(trigger) {
            matched += 1;
        }
    }

    if matched == 0 {
        return 0.0;
    }

    // Normalize score
    let base_score = matched as f32 / total_triggers as f32;

    // Bonus for multi-word matching (indicates stronger intent)
    let bonus = if matched >= 3 { 0.2 } else if matched >= 2 { 0.1 } else { 0.0 };

    base_score + bonus
}

/// Main semantic matching function.
///
/// Tokenizes the input, scores it against all registered IntentTemplates,
/// and returns an IntentMessage for the best match (if above threshold).
///
/// # Arguments
/// * `input` - Raw user input string (will be lowercased internally)
///
/// # Returns
/// * `Some(IntentMessage)` if an intent was recognized
/// * `None` if no intent matched above the threshold
///
/// # Future
/// This function will be replaced by an ONNX inference call:
///   let embedding = candle::encode(input);  // MiniLM-L6-v2
///   let scores = templates.iter().map(|t| cosine_sim(embedding, t.embedding));
///   return scores.max_by_score();
pub fn compute_similarity(input: &str) -> Option<IntentMessage> {
    // Lowercase the input for case-insensitive matching
    // In no_std, we do manual ASCII lowercasing
    let mut input_lower_buf = [0u8; 256];
    let input_bytes = input.as_bytes();
    let len = input_bytes.len().min(255);
    for i in 0..len {
        input_lower_buf[i] = input_bytes[i].to_ascii_lowercase();
    }
    let input_lower = core::str::from_utf8(&input_lower_buf[..len]).unwrap_or("");

    let mut best_score: f32 = 0.0;
    let mut best_template: Option<&IntentTemplate> = None;

    for template in INTENT_REGISTRY {
        let score = score_template(input_lower, template);
        if score > best_score {
            best_score = score;
            best_template = Some(template);
        }
    }

    if best_score >= MATCH_THRESHOLD {
        if let Some(template) = best_template {
            // Log the match
            crate::serial_write("[SEMANTIC] Matched intent: ");
            crate::serial_write(template.name);
            crate::serial_write(" (score=");
            // Format score with 2 decimal places
            let score_int = (best_score * 100.0) as u32;
            let mut s = arrayvec::ArrayString::<32>::new();
            let _ = core::fmt::Write::write_fmt(&mut s,
                format_args!("0.{:02})\n", score_int));
            crate::serial_write(s.as_str());

            // Build IntentMessage
            let priority = match template.priority {
                0 => Priority::Low,
                1 => Priority::Normal,
                2 => Priority::High,
                _ => Priority::Critical,
            };

            return Some(IntentMessage::new(
                ComponentId::HAL,           // Source: Shell (using HAL as proxy)
                ComponentId::Orchestrator,  // Destination: Orchestrator
                template.intent_id,
                priority,
                best_score.to_bits() as u64,  // Payload: similarity score as bits
            ));
        }
    }

    crate::serial_write("[SEMANTIC] No intent matched (score below threshold)\n");
    None
}

/// Return the number of registered intent templates
pub fn template_count() -> usize {
    INTENT_REGISTRY.len()
}

/// Initialize the semantic mapper (log registration)
pub fn init() {
    crate::serial_write("[SEMANTIC] Bilingual Semantic Mapper initialized\n");
    let mut s = arrayvec::ArrayString::<128>::new();
    let _ = core::fmt::Write::write_fmt(&mut s,
        format_args!("[SEMANTIC] {} intent templates registered (FR/EN)\n",
            INTENT_REGISTRY.len()));
    crate::serial_write(s.as_str());
    crate::serial_write("[SEMANTIC] Threshold: 0.08 (MVP keyword matching)\n");
    crate::serial_write("[SEMANTIC] Future: ONNX MiniLM-L6-v2 via candle crate\n");
}

/// Run a self-test of the semantic mapper
pub fn self_test() -> (u32, u32) {
    let mut passed = 0u32;
    let mut failed = 0u32;

    // Test 1: English "system status"
    crate::serial_write("  [SEMANTIC TEST 1/8] \"system status\"... ");
    match compute_similarity("system status") {
        Some(msg) if msg.intent_id == super::INTENT_SYSTEM_STATUS => {
            crate::serial_write("OK\n"); passed += 1;
        }
        _ => { crate::serial_write("FAIL\n"); failed += 1; }
    }

    // Test 2: French "etat systeme"
    crate::serial_write("  [SEMANTIC TEST 2/8] \"etat systeme\"... ");
    match compute_similarity("etat systeme") {
        Some(msg) if msg.intent_id == super::INTENT_SYSTEM_STATUS => {
            crate::serial_write("OK\n"); passed += 1;
        }
        _ => { crate::serial_write("FAIL\n"); failed += 1; }
    }

    // Test 3: English "list processes"
    crate::serial_write("  [SEMANTIC TEST 3/8] \"list processes\"... ");
    match compute_similarity("list processes") {
        Some(msg) if msg.intent_id == super::INTENT_LIST_PROCESSES => {
            crate::serial_write("OK\n"); passed += 1;
        }
        _ => { crate::serial_write("FAIL\n"); failed += 1; }
    }

    // Test 4: French "lister taches"
    crate::serial_write("  [SEMANTIC TEST 4/8] \"lister taches\"... ");
    match compute_similarity("lister taches") {
        Some(msg) if msg.intent_id == super::INTENT_LIST_PROCESSES => {
            crate::serial_write("OK\n"); passed += 1;
        }
        _ => { crate::serial_write("FAIL\n"); failed += 1; }
    }

    // Test 5: "clear"
    crate::serial_write("  [SEMANTIC TEST 5/8] \"clear\"... ");
    match compute_similarity("clear") {
        Some(msg) if msg.intent_id == super::INTENT_CLEAR_SCREEN => {
            crate::serial_write("OK\n"); passed += 1;
        }
        _ => { crate::serial_write("FAIL\n"); failed += 1; }
    }

    // Test 6: "nettoyer"
    crate::serial_write("  [SEMANTIC TEST 6/8] \"nettoyer\"... ");
    match compute_similarity("nettoyer") {
        Some(msg) if msg.intent_id == super::INTENT_CLEAR_SCREEN => {
            crate::serial_write("OK\n"); passed += 1;
        }
        _ => { crate::serial_write("FAIL\n"); failed += 1; }
    }

    // Test 7: "help"
    crate::serial_write("  [SEMANTIC TEST 7/8] \"help\"... ");
    match compute_similarity("help") {
        Some(msg) if msg.intent_id == super::INTENT_HELP => {
            crate::serial_write("OK\n"); passed += 1;
        }
        _ => { crate::serial_write("FAIL\n"); failed += 1; }
    }

    // Test 8: Unrecognized input
    crate::serial_write("  [SEMANTIC TEST 8/8] \"xyzzy foobar\"... ");
    match compute_similarity("xyzzy foobar") {
        None => {
            crate::serial_write("OK (correctly unrecognized)\n"); passed += 1;
        }
        Some(_) => { crate::serial_write("FAIL (false positive)\n"); failed += 1; }
    }

    (passed, failed)
}
