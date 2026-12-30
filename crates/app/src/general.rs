use adw::prelude::*;

use crate::{store::Store, ui};

pub fn page(store: &Store) -> gtk::Widget {
    let config = store.get().clone();
    let set = |change: fn(&mut kammil_core::Config, bool)| {
        let store = store.clone();
        move |on| store.edit(|c| change(c, on))
    };

    let main = ui::group("", "");
    main.add(&ui::switch("Suggestions", "Show hints while you type", config.enabled, set(|c, on| c.enabled = on)));
    main.add(&ui::switch(
        "Statistics",
        "Count accepted words per day. Only numbers are kept",
        config.statistics,
        set(|c, on| c.statistics = on),
    ));

    let writing = ui::group("Writing help", "Tab applies what is offered, the arrow keys choose, Esc closes.");
    writing.add(&ui::switch(
        "Correct typing mistakes",
        "Offered after a misspelt word",
        config.writing.typos,
        set(|c, on| c.writing.typos = on),
    ));
    writing.add(&ui::switch(
        "Emoji",
        "Type : and the beginning of a name, as in :smile",
        config.writing.emoji,
        set(|c, on| c.writing.emoji = on),
    ));
    writing.add(&ui::switch(
        "Find the right word",
        "Select a word to see others with that meaning, and press a number to swap it",
        config.writing.synonyms,
        set(|c, on| c.writing.synonyms = on),
    ));
    writing.add(&ui::switch(
        "Suggest in the middle of text",
        "Shown below the line when text follows the caret",
        config.writing.inside,
        set(|c, on| c.writing.inside = on),
    ));
    writing.add(&ui::switch(
        "Finish the current word only",
        "Shorter hints, for help with spelling",
        config.writing.only_word,
        set(|c, on| c.writing.only_word = on),
    ));

    let context = ui::group("Context", "What the AI may look at besides the text you are writing.");
    context.add(&ui::switch(
        "Window title",
        "Often names the document, the person or the page",
        config.context.window,
        set(|c, on| c.context.window = on),
    ));
    context.add(&ui::switch(
        "Text around the field",
        "Such as the message you are answering. Never passwords or other fields. Chromium and Brave share it only when started with --force-renderer-accessibility=complete",
        config.context.screen,
        set(|c, on| c.context.screen = on),
    ));

    let cloud = ui::group(
        "Cloud services",
        "Only used when Setup is set to a cloud service. Unless you allow more here, it gets the text near the caret and your instructions.",
    );
    cloud.add(&ui::switch(
        "Send the window title",
        "",
        config.context.cloud_window,
        set(|c, on| c.context.cloud_window = on),
    ));
    cloud.add(&ui::switch(
        "Send the text around the field",
        "Up to 1200 characters, if it is switched on above",
        config.context.cloud_screen,
        set(|c, on| c.context.cloud_screen = on),
    ));
    cloud.add(&ui::switch(
        "Send similar earlier writing",
        "Up to three short pieces of your typing history",
        config.context.cloud_history,
        set(|c, on| c.context.cloud_history = on),
    ));
    ui::page(&[&main, &writing, &context, &cloud])
}
