//! English text for the translation keys servers commonly send in chat, and
//! the `%s` / `%1$s` substitution the game uses.

fn english(key: &str) -> Option<&'static str> {
    Some(match key {
        "chat.type.text" => "<%s> %s",
        "chat.type.text.narrate" => "%s says %s",
        "chat.type.announcement" => "[%s] %s",
        "chat.type.emote" => "* %s %s",
        "chat.type.admin" => "[%s: %s]",
        "chat.type.team.text" => "%s <%s> %s",
        "chat.type.team.sent" => "-> %s <%s> %s",
        "commands.message.display.incoming" => "%s whispers to you: %s",
        "commands.message.display.outgoing" => "You whisper to %s: %s",
        "multiplayer.player.joined" => "%s joined the game",
        "multiplayer.player.joined.renamed" => "%s (formerly known as %s) joined the game",
        "multiplayer.player.left" => "%s left the game",
        "multiplayer.disconnect.kicked" => "Kicked by an operator",
        "multiplayer.disconnect.server_shutdown" => "Server closed",
        "multiplayer.disconnect.not_whitelisted" => "You are not white-listed on this server!",
        "multiplayer.disconnect.server_full" => "The server is full!",
        "multiplayer.disconnect.outdated_client" => "Incompatible client! Please use %s",
        "multiplayer.disconnect.incompatible" => "Incompatible client! Please use %s",
        "multiplayer.disconnect.unverified_username" => "Failed to verify username!",
        "multiplayer.disconnect.duplicate_login" => "You logged in from another location",
        "multiplayer.disconnect.timeout" => "Timed out",
        "multiplayer.disconnect.idling" => "You have been idle for too long!",
        "multiplayer.disconnect.banned" => "You are banned from this server.",
        "multiplayer.disconnect.banned.reason" => "You are banned from this server.\nReason: %s",
        "multiplayer.disconnect.missing_public_key" => "Missing profile public key.",
        "multiplayer.disconnect.unsigned_chat" => "Received chat packet with missing or invalid signature.",
        "chat.disabled.missingProfileKey" => "Chat disabled due to missing profile public key.",
        "disconnect.timeout" => "Timed out",
        "disconnect.closed" => "Connection closed",
        "disconnect.endOfStream" => "End of stream",
        "death.attack.generic" => "%s died",
        "death.attack.player" => "%s was slain by %s",
        "death.attack.mob" => "%s was slain by %s",
        "death.attack.fall" => "%s hit the ground too hard",
        "death.attack.lava" => "%s tried to swim in lava",
        "death.attack.drown" => "%s drowned",
        "death.attack.explosion.player" => "%s was blown up by %s",
        "death.fell.accident.generic" => "%s fell from a high place",
        "chat.type.advancement.task" => "%s has made the advancement %s",
        "chat.type.advancement.goal" => "%s has reached the goal %s",
        "chat.type.advancement.challenge" => "%s has completed the challenge %s",
        "commands.help.failed" => "Unknown command or insufficient permissions",
        "command.unknown.command" => "Unknown or incomplete command, see below for error",
        "gameMode.changed" => "Your game mode has been updated to %s",
        "gameMode.survival" => "Survival Mode",
        "gameMode.creative" => "Creative Mode",
        "gameMode.adventure" => "Adventure Mode",
        "gameMode.spectator" => "Spectator Mode",
        _ => return None,
    })
}

/// Fills a translation key's English text with `args`. Keys we don't know
/// use the server's fallback, or the key itself followed by its arguments.
pub fn translate(key: &str, fallback: Option<&str>, args: &[String]) -> String {
    let template = match english(key).or(fallback) {
        Some(t) => t,
        None => {
            return if args.is_empty() {
                key.to_string()
            } else {
                format!("{key} {}", args.join(" "))
            };
        }
    };
    format_args_into(template, args)
}

/// `%s` takes the next argument, `%1$s` a numbered one, `%%` is a percent.
pub fn format_args_into(template: &str, args: &[String]) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let chars: Vec<char> = template.chars().collect();
    let mut next = 0;
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%' && i + 1 < chars.len() {
            if chars[i + 1] == '%' {
                out.push('%');
                i += 2;
                continue;
            }
            if chars[i + 1] == 's' {
                if let Some(a) = args.get(next) {
                    out.push_str(a);
                }
                next += 1;
                i += 2;
                continue;
            }
            // %<n>$s
            let mut j = i + 1;
            let mut num = 0usize;
            while j < chars.len() && chars[j].is_ascii_digit() {
                num = num * 10 + chars[j].to_digit(10).unwrap() as usize;
                j += 1;
            }
            if j + 1 < chars.len() && j > i + 1 && chars[j] == '$' && chars[j + 1] == 's' {
                if let Some(a) = args.get(num.saturating_sub(1)) {
                    out.push_str(a);
                }
                i = j + 2;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Removes legacy `§x` colour codes, which some servers still put in text.
pub fn strip_legacy_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_key() {
        let args = vec!["Steve".to_string(), "hello".to_string()];
        assert_eq!(translate("chat.type.text", None, &args), "<Steve> hello");
    }

    #[test]
    fn positional_and_percent() {
        let args = vec!["a".to_string(), "b".to_string()];
        assert_eq!(format_args_into("%2$s then %1$s, 100%%", &args), "b then a, 100%");
    }

    #[test]
    fn unknown_key_uses_fallback_then_key() {
        assert_eq!(translate("x.y", Some("fb %s"), &["1".into()]), "fb 1");
        assert_eq!(translate("x.y", None, &["1".into()]), "x.y 1");
    }

    #[test]
    fn strips_colour_codes() {
        assert_eq!(strip_legacy_codes("§aGreen §lbold"), "Green bold");
    }
}
