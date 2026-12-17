//! Anleitungen zum Installieren und Anmelden der einzelnen Anbieter (angezeigt unter Einstellungen → Konten).
//! Befehle stehen so da, wie sie in PowerShell eingegeben werden.

use crate::store::Provider;

pub struct Step {
    pub text: &'static str,
    /// Befehl zum Kopieren (None = reiner Hinweis)
    pub cmd: Option<&'static str>,
}

pub struct Guide {
    pub intro: &'static str,
    pub steps: Vec<Step>,
    pub note: Option<&'static str>,
    pub url: &'static str,
    pub url_label: &'static str,
}

const fn s(text: &'static str) -> Step {
    Step { text, cmd: None }
}

const fn c(text: &'static str, cmd: &'static str) -> Step {
    Step { text, cmd: Some(cmd) }
}

/// So oeffnet man PowerShell; steht bei jedem Anbieter im ersten Schritt, der einen Befehl braucht.
pub const OPEN_TERMINAL: &str = "Öffne PowerShell: Windows-Taste drücken, „PowerShell“ tippen, Enter. Dort fügst du die Befehle ein (Rechtsklick fügt ein).";

pub fn guide(p: Provider) -> Guide {
    match p {
        Provider::Claude => Guide {
            intro: "Claude Code ist der Programmier-Agent von Anthropic. Du brauchst ein Claude-Abo (Pro oder Max) oder ein Konto mit Guthaben. Pulsar nutzt dein Abo, einen API-Schlüssel brauchst du nicht.",
            steps: vec![
                c("Installieren: Befehl in PowerShell einfügen.", "irm https://claude.ai/install.ps1 | iex"),
                c("Alternativ, wenn du Node.js hast:", "npm i -g @anthropic-ai/claude-code"),
                s("Anmelden: Klicke bei Claude Code auf „Anmelden“. Es öffnet sich ein Terminal. Gib dort /login ein und bestätige die Anmeldung im Browser."),
                c("Prüfen, ob es klappt (in einem neuen PowerShell-Fenster):", "claude --version"),
            ],
            note: Some("Danach kannst du in der Modellauswahl „Claude“ wählen und losschreiben."),
            url: "https://github.com/anthropics/claude-code",
            url_label: "Projektseite öffnen",
        },
        Provider::Codex => Guide {
            intro: "Codex ist der Programmier-Agent von OpenAI. Du brauchst ein ChatGPT-Konto (Plus oder Pro). Einen API-Schlüssel brauchst du nicht.",
            steps: vec![
                c("Installieren: Befehl in PowerShell einfügen.", "winget install --id OpenAI.Codex"),
                c("Alternativ, wenn du Node.js hast:", "npm i -g @openai/codex"),
                c("Anmelden: Klicke bei Codex auf „Anmelden“ oder gib im Terminal ein:", "codex login"),
                c("Prüfen (in einem neuen PowerShell-Fenster):", "codex --version"),
            ],
            note: Some("Ist Codex nach der Installation nicht gleich da, schließe Pulsar einmal und starte es neu."),
            url: "https://github.com/openai/codex",
            url_label: "Projektseite öffnen",
        },
        Provider::Agy => Guide {
            intro: "Antigravity ist der Programmier-Agent von Google mit Gemini-Modellen. Pulsar nutzt dessen Kommandozeile „agy“, die zur Antigravity-Installation gehört. Du brauchst ein Google-Konto.",
            steps: vec![
                s("Installieren: Lade Antigravity über den Knopf unten von der Webseite und führe das Installationsprogramm aus. Die Kommandozeile agy ist dabei."),
                c("Prüfen (in einem neuen PowerShell-Fenster):", "agy --version"),
                c("Anmelden: Klicke bei Antigravity auf „Anmelden“ oder gib im Terminal ein:", "agy login"),
                s("Danach zeigt Pulsar die Gemini-Modelle in der Modellauswahl und dein Wochenlimit in der Limit-Anzeige."),
            ],
            note: Some("Antigravity hat ein Wochenlimit. Pulsar liest es nach jeder Antwort neu aus."),
            url: "https://antigravity.google",
            url_label: "Antigravity-Webseite öffnen",
        },
        Provider::OpenCode => Guide {
            intro: "OpenCode ist ein offener Programmier-Agent, der viele Anbieter und Modelle nutzen kann. Einige Modelle („…-free“) sind kostenlos und laufen ohne Anmeldung.",
            steps: vec![
                c("Node.js wird gebraucht (von nodejs.org). Prüfen, ob es da ist:", "node --version"),
                c("Installieren: Befehl in PowerShell einfügen.", "npm i -g opencode-ai"),
                s("Kostenlose Modelle („…-free“) laufen sofort, ohne Anmeldung."),
                c("Nur für Modelle, die nicht kostenlos sind (z. B. von OpenAI, Anthropic oder Google): Klicke auf „Anmelden“ oder gib im Terminal ein:", "opencode auth login"),
                c("Prüfen (in einem neuen PowerShell-Fenster):", "opencode --version"),
            ],
            note: Some("Die Modelle erscheinen danach in der Modellauswahl unter „OpenCode“."),
            url: "https://opencode.ai",
            url_label: "OpenCode-Webseite öffnen",
        },
        Provider::Ollama => Guide {
            intro: "Ollama führt KI-Modelle lokal auf deinem PC aus. Kostenlos, ohne Konto, und deine Daten bleiben bei dir. Große Modelle brauchen viel Arbeitsspeicher oder Grafikspeicher.",
            steps: vec![
                c("Installieren: Befehl in PowerShell einfügen.", "winget install --id Ollama.Ollama"),
                s("Ein Modell laden: Gehe zu Einstellungen → Lokale Modelle und klicke bei einem Modell auf „Herunterladen“. Pulsar zeigt dir dort, welche Modelle auf deinen PC passen."),
                c("Oder im Terminal, zum Beispiel ein kleines Modell:", "ollama pull llama3.2:3b"),
                s("Ollama startet Pulsar bei Bedarf selbst im Hintergrund, du musst nichts weiter tun."),
            ],
            note: Some("Eine Anmeldung gibt es bei Ollama nicht."),
            url: "https://ollama.com",
            url_label: "Ollama-Webseite öffnen",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_provider_has_a_guide_with_commands_and_a_link() {
        for p in Provider::ALL {
            let g = guide(p);
            assert!(g.steps.len() >= 3, "{}: zu wenige Schritte", p.name());
            assert!(g.url.starts_with("https://"));
            assert!(!g.intro.is_empty());
            for st in g.steps {
                assert!(!st.text.is_empty());
                if let Some(cmd) = st.cmd {
                    // Befehle werden unveraendert kopiert: keine Zeilenumbrueche, keine Platzhalter
                    assert!(!cmd.contains('\n') && !cmd.contains('<'), "{cmd}");
                }
            }
        }
    }
}
