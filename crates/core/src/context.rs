//! What a model gets to know besides the text itself.

use crate::{complete::Prompt, config::Config, controller::Field};

/// The settings app, where the instructions are written.
const SETTINGS: &str = "io.github.abdulrahman1s.Kammil.Settings";

/// The window that has the focus.
#[derive(Debug, Clone, Copy, Default)]
pub struct Place<'a> {
    pub app_id: &'a str,
    pub title: &'a str,
    /// What it shows above the text field.
    pub screen: &'a str,
}

/// Whether earlier writing may be part of a prompt.
pub fn uses_history(config: &Config) -> bool {
    config.context.history && (!config.ai.service.is_cloud() || config.context.cloud_history)
}

/// Whether the text around the field may be part of a prompt.
pub fn uses_screen(config: &Config) -> bool {
    config.context.screen && (!config.ai.service.is_cloud() || config.context.cloud_screen)
}

/// `examples` are similar earlier writing. Everything is left out that the
/// settings do not allow for the chosen service.
pub fn prompt(config: &Config, place: Place, examples: &[String], field: Field) -> Prompt {
    let examples = if uses_history(config) { examples.to_vec() } else { Vec::new() };
    let mut instructions = Vec::new();
    // Where the instructions are written, a model would see them twice and
    // begin to repeat them.
    if place.app_id != SETTINGS {
        instructions.push(config.instructions.clone());
        if let Some(app) = config.apps.get(place.app_id) {
            instructions.push(app.instructions.clone());
        }
    }
    let title = place.title.trim();
    let wanted = config.context.window && (!config.ai.service.is_cloud() || config.context.cloud_window);
    let title = (wanted && !title.is_empty() && !names_text(title, &field.before)).then(|| title.to_owned());
    let screen = place.screen.trim();
    let screen = (uses_screen(config) && !screen.is_empty()).then(|| screen.to_owned());
    instructions.retain(|text| !text.trim().is_empty());
    Prompt { before: field.before, after: field.after, title, screen, examples, instructions }
}

/// Some editors make the title from the first line of the text.
fn names_text(title: &str, before: &str) -> bool {
    before.lines().map(str::trim).filter(|line| !line.is_empty()).any(|line| {
        let same = title.chars().zip(line.chars()).take_while(|(a, b)| a == b).count();
        same >= 6 || same == line.chars().count()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{App, Service};

    const MAIL: Place = Place { app_id: "mail", title: "Re: salary of Omar", screen: "When is the wedding?" };

    /// Everything a config can add to a prompt.
    fn full(service: Service) -> Config {
        let mut config = Config { instructions: "My name is Khaled.".into(), ..Default::default() };
        config.ai.service = service;
        config.context.history = true;
        config.context.window = true;
        config.context.screen = true;
        config.apps.insert("mail".into(), App { instructions: "Be formal.".into(), ..Default::default() });
        config
    }

    fn notes(config: &Config, place: Place, before: &str) -> String {
        let field = Field { before: before.into(), ..Default::default() };
        let prompt = prompt(config, place, &["see you at the gym".into()], field);
        [prompt.examples, prompt.instructions, prompt.title.into_iter().chain(prompt.screen).collect()]
            .concat()
            .join("\n")
    }

    #[test]
    fn everything_stays_available_to_a_local_model() {
        let all = notes(&full(Service::Local), MAIL, "Dear");
        for part in ["see you at the gym", "My name is Khaled.", "Be formal.", "Re: salary of Omar", "wedding"] {
            assert!(all.contains(part), "{part} is missing from {all}");
        }
    }

    #[test]
    fn a_cloud_service_gets_only_what_was_allowed() {
        for service in [Service::OpenAi, Service::Anthropic] {
            let mut config = full(service);
            let all = notes(&config, MAIL, "Dear");
            assert!(all.contains("My name is Khaled.") && all.contains("Be formal."));
            assert!(!all.contains("gym") && !all.contains("salary") && !all.contains("wedding"), "{all}");
            config.context.cloud_window = true;
            let all = notes(&config, MAIL, "Dear");
            assert!(!all.contains("gym") && all.contains("salary"), "{all}");
            config.context.cloud_window = false;
            config.context.cloud_history = true;
            let all = notes(&config, MAIL, "Dear");
            assert!(all.contains("gym") && !all.contains("salary") && !all.contains("wedding"), "{all}");
            config.context.cloud_history = false;
            config.context.cloud_screen = true;
            let all = notes(&config, MAIL, "Dear");
            assert!(all.contains("wedding") && !all.contains("salary"), "{all}");
        }
    }

    #[test]
    fn switched_off_is_off() {
        let mut config = full(Service::Local);
        config.context = Default::default();
        config.context.history = false;
        config.context.window = false;
        config.context.cloud_history = true;
        config.context.cloud_window = true;
        config.context.cloud_screen = true;
        let all = notes(&config, MAIL, "Dear");
        assert!(!all.contains("gym") && !all.contains("salary") && !all.contains("wedding"), "{all}");
    }

    #[test]
    fn instructions_are_not_repeated_where_they_are_written() {
        let place = Place { app_id: SETTINGS, title: "Kammil", screen: "" };
        assert!(!notes(&full(Service::Local), place, "My name is").contains("Khaled"));
    }

    #[test]
    fn instructions_of_one_app_stay_there() {
        let place = Place { app_id: "chat", title: "Omar", screen: "" };
        assert!(!notes(&full(Service::Local), place, "hey").contains("formal"));
    }

    #[test]
    fn titles_made_from_the_text_say_nothing() {
        assert!(names_text("Shopping list (Draft)", "Shopping list\nmilk"));
        assert!(names_text("Hi - Editor", "Hi"));
        assert!(!names_text("Inbox - Mail", "In the morning"));
        assert!(!names_text("Inbox", "\n\n"));
    }
}
