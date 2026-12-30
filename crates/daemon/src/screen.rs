//! What the window shows around the text field, such as the message that is
//! being answered. Programs offer it to screen readers over AT-SPI. Only used
//! when switched on; what is read stays in memory and is never logged.

use std::{collections::HashMap, path::PathBuf, time::Duration};

use anyhow::{Context, Result, anyhow};
use futures_util::{StreamExt, stream};
use tokio::{sync::watch, time::timeout};
use tracing::{debug, warn};
use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Variant, connection, zvariant::DynamicType};

use crate::{
    browser,
    mailbox::{News, Sender},
};

/// More would slow down the first hint and says little.
const NODES: usize = 1500;
/// Of a longer list the end is read, as chats have the newest there.
const CHILDREN: usize = 300;
const AT_ONCE: usize = 64;
const PATIENCE: Duration = Duration::from_millis(1500);
/// Programs begin to share their text only after they were asked, and some tell
/// screen readers later than us that a field has the focus.
const TRIES: [u64; 3] = [0, 400, 1500];

/// Characters for the model.
const LENGTH: usize = 1200;
/// With less than this above the field, what is below it helps too.
const LITTLE: usize = 200;

/// Which window to read.
#[derive(Clone)]
pub struct Look {
    pub id: u64,
    pub pid: i32,
    pub title: String,
}

#[derive(Clone, Default)]
struct Want {
    on: bool,
    look: Option<Look>,
}

pub struct Screen {
    want: watch::Sender<Want>,
}

impl Screen {
    pub fn start(news: Sender) -> Result<Self> {
        let (want, wanted) = watch::channel(Want::default());
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        std::thread::Builder::new().name("screen".into()).spawn(move || runtime.block_on(run(wanted, news)))?;
        Ok(Self { want })
    }

    pub fn switch(&self, on: bool) {
        self.want.send_if_modified(|want| {
            let changed = want.on != on;
            *want = Want { on, look: want.look.take().filter(|_| on) };
            changed
        });
    }

    /// An earlier look is given up.
    pub fn look(&self, look: Look) {
        self.want.send_modify(|want| want.look = Some(look));
    }
}

async fn run(mut wanted: watch::Receiver<Want>, news: Sender) {
    let mut on = false;
    let mut bus = None;
    let mut browser: Option<tokio::task::JoinHandle<()>> = None;
    while wanted.changed().await.is_ok() {
        let want = wanted.borrow_and_update().clone();
        if want.on != on {
            on = want.on;
            if let Some(old) = browser.take() {
                old.abort();
            }
            browser = on.then(|| tokio::spawn(browser::listen(news.clone())));
            if let Err(error) = share(on).await {
                warn!("text of other programs: {error:#}");
            }
        }
        let Some(at) = want.look.filter(|_| on) else { continue };
        tokio::select! {
            text = look(&mut bus, &at) => news.send(News::Screen { id: at.id, text }),
            // The next round takes the new wish.
            _ = changed(wanted.clone()) => {}
        }
    }
}

async fn changed(mut wanted: watch::Receiver<Want>) {
    let _ = wanted.changed().await;
}

async fn look(bus: &mut Option<Connection>, at: &Look) -> String {
    for wait in TRIES {
        tokio::time::sleep(Duration::from_millis(wait)).await;
        let started = std::time::Instant::now();
        let found = timeout(PATIENCE, async {
            if bus.is_none() {
                *bus = Some(connect().await?);
            }
            read(bus.as_ref().context("no bus")?, at).await
        });
        match found.await.unwrap_or_else(|_| Err(anyhow!("it took too long"))) {
            Ok(text) => {
                debug!(ms = started.elapsed().as_millis() as u64, length = text.len(), "text around the field");
                return text;
            }
            Err(error) => {
                debug!("text around the field: {error:#}");
                *bus = None;
            }
        }
    }
    String::new()
}

const BUS: &str = "org.a11y.Bus";
const STATUS: &str = "org.a11y.Status";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const NODE: &str = "org.a11y.atspi.Accessible";

/// Remembers over a restart that it was us who asked programs to share.
fn mark() -> PathBuf {
    kammil_core::config::data_folder().join("shares-text")
}

/// Programs share their text only while somebody says that it is needed.
async fn share(on: bool) -> Result<()> {
    let session = Connection::session().await?;
    let get = async |name: &str| -> Result<bool> {
        let reply = session.call_method(Some(BUS), "/org/a11y/bus", Some(PROPERTIES), "Get", &(STATUS, name)).await?;
        Ok(reply.body().deserialize::<OwnedVariant>()?.try_into()?)
    };
    let shared = get("IsEnabled").await?;
    // A screen reader that was started since then needs it too.
    if shared == on || (!on && (!mark().exists() || get("ScreenReaderEnabled").await.unwrap_or(false))) {
        return Ok(());
    }
    let value = (STATUS, "IsEnabled", Variant::from(on));
    session.call_method(Some(BUS), "/org/a11y/bus", Some(PROPERTIES), "Set", &value).await?;
    if on {
        std::fs::create_dir_all(kammil_core::config::data_folder())?;
        std::fs::write(mark(), "")?;
    } else {
        std::fs::remove_file(mark())?;
    }
    Ok(())
}

async fn connect() -> Result<Connection> {
    let session = Connection::session().await?;
    let reply = session.call_method(Some(BUS), "/org/a11y/bus", Some(BUS), "GetAddress", &()).await?;
    let address: String = reply.body().deserialize()?;
    Ok(connection::Builder::address(address.as_str()).build().await?)
}

type Reference = (String, OwnedObjectPath);

async fn ask<T>(bus: &Connection, node: &Reference, interface: &str, method: &str, body: &T) -> Result<zbus::Message>
where
    T: serde::Serialize + DynamicType + Sync,
{
    Ok(bus.call_method(Some(node.0.as_str()), &node.1, Some(interface), method, body).await?)
}

async fn children(bus: &Connection, node: &Reference) -> Result<Vec<Reference>> {
    Ok(ask(bus, node, NODE, "GetChildren", &()).await?.body().deserialize()?)
}

async fn name(bus: &Connection, node: &Reference) -> String {
    let get = async {
        let reply = ask(bus, node, PROPERTIES, "Get", &(NODE, "Name")).await?;
        anyhow::Ok(String::try_from(reply.body().deserialize::<OwnedVariant>()?)?)
    };
    get.await.unwrap_or_default()
}

async fn text(bus: &Connection, node: &Reference) -> String {
    let get = async {
        let reply = ask(bus, node, "org.a11y.atspi.Text", "GetText", &(0i32, -1i32)).await?;
        anyhow::Ok(reply.body().deserialize::<String>()?)
    };
    get.await.unwrap_or_default()
}

async fn state(bus: &Connection, node: &Reference) -> Result<u64> {
    let bits: Vec<u32> = ask(bus, node, NODE, "GetState", &()).await?.body().deserialize()?;
    Ok(bits.iter().take(2).rev().fold(0, |all, part| all << 32 | u64::from(*part)))
}

async fn place(bus: &Connection, node: &Reference) -> Option<Area> {
    /// Counted from the corner of the window.
    const WINDOW: u32 = 1;
    let reply = ask(bus, node, "org.a11y.atspi.Component", "GetExtents", &(WINDOW,)).await.ok()?;
    let (left, _, width, height) = reply.body().deserialize::<(i32, i32, i32, i32)>().ok()?;
    Some(Area { left, width, height })
}

const ACTIVE: u64 = 1 << 1;
const EDITABLE: u64 = 1 << 7;
const FOCUSED: u64 = 1 << 12;
const SHOWING: u64 = 1 << 25;

const LINK: u32 = 88;
const STATIC: u32 = 116;
const LANDMARK: u32 = 110;
const DIALOG: u32 = 16;
const PASSWORD: u32 = 40;
const TEXT: u32 = 61;
const ENTRY: u32 = 79;
/// Pages, mails and the like, as opposed to the program around them.
const DOCUMENTS: [u32; 6] = [82, 92, 93, 94, 95, 96];
/// Check boxes, menus, tabs, buttons, sliders, bars, tips, terminals and
/// passwords.
const CONTROLS: [u32; 22] = [7, 8, 33, 34, 35, 37, 38, 40, 41, 42, 43, 44, 45, 48, 51, 52, 54, 60, 62, 63, 64, 104];

#[derive(Debug, Default)]
struct Node {
    role: u32,
    state: u64,
    children: Vec<usize>,
    /// Has U+FFFC in the place of each child, if there is any.
    text: String,
    /// The outermost document that it is in.
    document: Option<usize>,
    /// Only known of the field and of what has something in it.
    place: Option<Area>,
}

/// In the window.
#[derive(Clone, Copy, Debug)]
struct Area {
    left: i32,
    width: i32,
    height: i32,
}

impl Area {
    /// Beside the field stand other things than what is being answered, such as
    /// the list of all chats. A label beside it is not as tall.
    fn beside(self, field: Self, window: Self) -> bool {
        let apart = self.left + self.width <= field.left + 2 || self.left >= field.left + field.width - 2;
        apart && self.width > 0 && self.height >= window.height / 2
    }
}

impl Node {
    fn field(&self) -> bool {
        self.state & FOCUSED != 0 && (self.state & EDITABLE != 0 || matches!(self.role, PASSWORD | TEXT | ENTRY))
    }

    /// Nothing in it is of interest. Outside of documents something visible can
    /// be in something hidden.
    fn closed(&self) -> bool {
        let hidden = self.state & SHOWING == 0 && self.document.is_some();
        hidden || CONTROLS.contains(&self.role) || self.state & EDITABLE != 0
    }
}

/// Finds the program and gives the text around its focused field.
async fn read(bus: &Connection, Look { pid, title, .. }: &Look) -> Result<String> {
    let root = ("org.a11y.atspi.Registry".to_owned(), path("/org/a11y/atspi/accessible/root")?);
    let programs = children(bus, &root).await?;
    let mut program = None;
    for candidate in programs {
        let body = &candidate.0;
        let reply = bus
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "GetConnectionUnixProcessID",
                body,
            )
            .await;
        // One that has just ended is no reason to stop.
        let Ok(reply) = reply else { continue };
        if i32::try_from(reply.body().deserialize::<u32>()?) == Ok(*pid) {
            program = Some(candidate);
            break;
        }
    }
    let program = program.context("this program shares nothing")?;
    let mut windows = Vec::new();
    for window in children(bus, &program).await? {
        let active = state(bus, &window).await.is_ok_and(|state| state & ACTIVE != 0);
        windows.push((window, active));
    }
    // Chromium does not say which one is active.
    if windows.iter().any(|(_, active)| *active) {
        windows.retain(|(_, active)| *active);
    } else if windows.len() > 1 {
        for (window, active) in &mut windows {
            *active = name(bus, window).await == *title;
        }
        windows.retain(|(_, active)| *active);
    }
    let windows = windows.into_iter().map(|(window, _)| window).collect();
    let nodes = walk(bus, windows).await;
    around(&nodes).with_context(|| format!("no field has the focus among {} parts", nodes.len()))
}

fn path(path: &str) -> Result<OwnedObjectPath> {
    Ok(ObjectPath::try_from(path)?.to_owned().into())
}

/// The first node stands for the program.
async fn walk(bus: &Connection, windows: Vec<Reference>) -> Vec<Node> {
    let mut nodes = vec![Node { children: (1..=windows.len()).collect(), ..Default::default() }];
    nodes.extend(windows.iter().map(|_| Node::default()));
    let mut level: Vec<(usize, Reference)> = windows.into_iter().enumerate().map(|(i, w)| (i + 1, w)).collect();
    let mut loaded = 0;
    while !level.is_empty() && loaded < NODES {
        level.truncate(NODES - loaded);
        loaded += level.len();
        let documents: HashMap<usize, Option<usize>> = level.iter().map(|(i, _)| (*i, nodes[*i].document)).collect();
        let found: Vec<_> = stream::iter(level)
            .map(|(at, node)| {
                let above = documents[&at];
                async move { (at, load(bus, &node, at, above).await) }
            })
            .buffer_unordered(AT_ONCE)
            .collect()
            .await;
        level = Vec::new();
        for (at, part) in found {
            let Ok((mut node, inside)) = part else { continue };
            let first = nodes.len();
            node.children = (first..first + inside.len()).collect();
            nodes.extend(inside.iter().map(|_| Node { document: node.document, ..Default::default() }));
            let skipped = inside.len().saturating_sub(CHILDREN);
            level.extend(inside.into_iter().enumerate().skip(skipped).map(|(i, child)| (first + i, child)));
            nodes[at] = node;
        }
    }
    nodes
}

async fn load(
    bus: &Connection,
    reference: &Reference,
    at: usize,
    above: Option<usize>,
) -> Result<(Node, Vec<Reference>)> {
    let role = async { anyhow::Ok(ask(bus, reference, NODE, "GetRole", &()).await?.body().deserialize::<u32>()?) };
    let (role, state) = tokio::try_join!(role, state(bus, reference))?;
    let document = above.or(DOCUMENTS.contains(&role).then_some(at));
    let mut node = Node { role, state, document, ..Default::default() };
    if node.field() {
        node.place = place(bus, reference).await;
        return Ok((node, Vec::new()));
    }
    if node.closed() {
        return Ok((node, Vec::new()));
    }
    let inside = children(bus, reference).await?;
    if !inside.is_empty() {
        node.place = place(bus, reference).await;
    }
    if state & SHOWING != 0 {
        node.text = text(bus, reference).await;
        if node.text.is_empty() && inside.is_empty() {
            node.text = name(bus, reference).await;
        }
    }
    Ok((node, inside))
}

/// The text before the focused field, and after it if that is little. `None`
/// if there is no such field.
fn around(nodes: &[Node]) -> Option<String> {
    let field = nodes.iter().position(Node::field)?;
    if nodes[field].role == PASSWORD {
        return Some(String::new());
    }
    // The tabs and bars around a page are not what is written about, nor is what
    // is behind a dialog.
    let above = above(nodes, field);
    let document = nodes[field].document.filter(|document| *document != field);
    let dialog = above.iter().copied().find(|at| nodes[*at].role == DIALOG);
    // The page itself can be longer than the window.
    let window = above.iter().rev().find_map(|at| nodes[*at].place);
    let mut page = Page { nodes, field, window, lines: vec![String::new()], split: None };
    page.add(dialog.or(document).unwrap_or(0));
    let split = page.split?;
    let tidy = |lines: &[String]| {
        let mut lines: Vec<String> = lines
            .iter()
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|line| line.chars().any(char::is_alphabetic))
            .collect();
        lines.dedup();
        lines
    };
    let above = tidy(&page.lines[..split]);
    let mut kept = within(above.iter().rev(), LENGTH);
    kept.reverse();
    if kept.iter().map(|line| line.chars().count()).sum::<usize>() < LITTLE {
        kept.extend(within(tidy(&page.lines[split..]).iter(), LENGTH / 2));
    }
    Some(kept.join("\n"))
}

/// What the field is in, nearest first.
fn above(nodes: &[Node], field: usize) -> Vec<usize> {
    let mut parents = vec![None; nodes.len()];
    for (at, node) in nodes.iter().enumerate() {
        node.children.iter().for_each(|child| parents[*child] = Some(at));
    }
    std::iter::successors(parents[field], |at| parents[*at]).collect()
}

/// As many whole lines as fit. A very long first one is cut.
fn within<'a>(lines: impl Iterator<Item = &'a String>, mut room: usize) -> Vec<String> {
    let mut kept = Vec::new();
    for line in lines {
        let length = line.chars().count();
        if length > room {
            if kept.is_empty() {
                kept.push(line.chars().skip(length - room).collect());
            }
            break;
        }
        room -= length;
        kept.push(line.clone());
    }
    kept
}

struct Page<'a> {
    nodes: &'a [Node],
    field: usize,
    window: Option<Area>,
    lines: Vec<String>,
    /// The first line after the field.
    split: Option<usize>,
}

impl Page<'_> {
    fn add(&mut self, at: usize) {
        let node = &self.nodes[at];
        if at == self.field {
            self.end_line();
            self.split = Some(self.lines.len() - 1);
            return;
        }
        if self.beside(at) {
            return;
        }
        // Firefox does not always say that something is for navigation.
        if node.role == LANDMARK && !self.says_something(at, true) {
            return;
        }
        let inline = matches!(node.role, LINK | STATIC);
        if !inline {
            self.end_line();
        }
        // Some give the places of all their children in their text. Others repeat
        // the text of the children, which is then read there.
        let placed = node.text.matches('\u{fffc}').count() == node.children.len();
        if placed || !node.children.iter().any(|child| self.says_something(*child, false)) {
            let mut children = node.children.iter();
            for (i, part) in node.text.split('\u{fffc}').enumerate() {
                if i > 0
                    && let Some(child) = children.next()
                {
                    self.add(*child);
                }
                for (i, line) in part.split('\n').enumerate() {
                    if i > 0 {
                        self.end_line();
                    }
                    self.lines.last_mut().expect("there is always a line").push_str(line);
                }
            }
        } else {
            node.children.iter().for_each(|child| self.add(*child));
        }
        if !inline {
            self.end_line();
        }
    }

    fn beside(&self, at: usize) -> bool {
        let (Some(place), Some(field), Some(window)) =
            (self.nodes[at].place, self.nodes[self.field].place, self.window)
        else {
            return false;
        };
        place.beside(field, window) && !self.has_field(at)
    }

    fn has_field(&self, at: usize) -> bool {
        at == self.field || self.nodes[at].children.iter().any(|child| self.has_field(*child))
    }

    fn end_line(&mut self) {
        if self.lines.last().is_some_and(|line| !line.is_empty()) {
            self.lines.push(String::new());
        }
    }

    /// Has text or the field in it. `new` leaves out what only links say.
    fn says_something(&self, at: usize, new: bool) -> bool {
        let node = &self.nodes[at];
        at == self.field
            || !(new && node.role == LINK)
                && (node.text.chars().any(char::is_alphanumeric)
                    || node.children.iter().any(|child| self.says_something(*child, new)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTION: u32 = 85;
    const PARAGRAPH: u32 = 73;
    const WEB: u32 = 95;

    fn node(role: u32, text: &str, children: &[usize]) -> Node {
        Node { role, state: SHOWING, children: children.into(), text: text.into(), ..Default::default() }
    }

    fn field(role: u32) -> Node {
        Node { role, state: SHOWING | FOCUSED | EDITABLE, ..Default::default() }
    }

    #[test]
    fn links_stay_in_their_sentence() {
        let nodes = [
            node(0, "", &[1, 3]),
            node(PARAGRAPH, "See \u{fffc}, please", &[2]),
            node(LINK, "the plan", &[]),
            field(ENTRY),
        ];
        assert_eq!(around(&nodes).unwrap(), "See the plan, please");
    }

    #[test]
    fn menus_of_links_are_left_out() {
        let page = |note| {
            [
                node(0, "", &[1, 4]),
                node(LANDMARK, "\u{fffc} \u{fffc}", &[2, 3]),
                node(LINK, "Home", &[]),
                node(PARAGRAPH, note, &[]),
                field(ENTRY),
            ]
        };
        assert_eq!(around(&page("")).unwrap(), "");
        assert_eq!(around(&page("Omar: hi")).unwrap(), "Home\nOmar: hi");
    }

    #[test]
    fn a_page_is_read_without_the_program_around_it() {
        let mut nodes = [
            node(0, "", &[1, 2]),
            node(29, "Bookmarks of the browser", &[]),
            node(WEB, "\u{fffc}\u{fffc}\u{fffc}", &[3, 4, 5]),
            node(SECTION, "Are you coming?\nهات معاك التلج", &[]),
            field(ENTRY),
            node(SECTION, "Terms", &[]),
        ];
        nodes[2..].iter_mut().for_each(|n| n.document = Some(2));
        assert_eq!(around(&nodes).unwrap(), "Are you coming?\nهات معاك التلج\nTerms");
    }

    #[test]
    fn the_nearest_lines_are_kept() {
        let line = |i: usize| format!("line {i} {}", "word ".repeat(20).trim());
        let text: Vec<String> = (0..50).map(line).collect();
        let nodes = [node(0, "", &[1, 2, 3]), node(SECTION, &text.join("\n"), &[]), field(ENTRY), node(29, "End", &[])];
        let seen = around(&nodes).unwrap();
        assert!(seen.ends_with(&line(49)) && !seen.contains("line 0 "), "{seen}");
        assert!(seen.chars().count() <= LENGTH + 50);
        let nodes = [node(0, "", &[1, 2]), node(SECTION, &"ل".repeat(5000), &[]), field(ENTRY)];
        assert_eq!(around(&nodes).unwrap().chars().count(), LENGTH);
    }

    #[test]
    fn columns_beside_the_field_are_left_out() {
        let place = |left, width, height| Some(Area { left, width, height });
        let nodes = |list_height| {
            [
                Node { place: place(0, 1000, 800), ..node(0, "", &[1, 3, 5]) },
                Node { place: place(0, 300, list_height), ..node(SECTION, "\u{fffc}", &[2]) },
                node(PARAGRAPH, "Omar: secret", &[]),
                Node { place: place(300, 700, 700), ..node(SECTION, "\u{fffc}", &[4]) },
                node(PARAGRAPH, "Are you coming?", &[]),
                Node { place: place(350, 600, 40), ..field(ENTRY) },
            ]
        };
        assert_eq!(around(&nodes(800)).unwrap(), "Are you coming?");
        assert_eq!(around(&nodes(40)).unwrap(), "Omar: secret\nAre you coming?", "a label");
    }

    #[test]
    fn nothing_from_behind_a_dialog() {
        let nodes = [
            node(0, "", &[1, 2]),
            node(SECTION, "Behind", &[]),
            node(DIALOG, "", &[3, 4]),
            node(PARAGRAPH, "Your answer to Khaled", &[]),
            field(ENTRY),
        ];
        assert_eq!(around(&nodes).unwrap(), "Your answer to Khaled");
    }

    #[test]
    fn repeated_text_is_taken_once() {
        let nodes = [node(0, "", &[1, 3]), node(PARAGRAPH, "Hello", &[2]), node(STATIC, "Hello", &[]), field(ENTRY)];
        assert_eq!(around(&nodes).unwrap(), "Hello");
        // Chromium gives places for some children only.
        let nodes = [
            node(0, "", &[1, 5]),
            node(PARAGRAPH, "See \u{fffc}, please", &[2, 3, 4]),
            node(STATIC, "See ", &[]),
            node(LINK, "the plan", &[]),
            node(STATIC, ", please", &[]),
            field(ENTRY),
        ];
        assert_eq!(around(&nodes).unwrap(), "See the plan, please");
    }

    #[test]
    fn other_fields_and_passwords_are_closed() {
        assert!(node(PASSWORD, "", &[]).closed());
        assert!(Node { state: SHOWING | EDITABLE, role: ENTRY, ..Default::default() }.closed());
        assert!(Node { document: Some(1), role: SECTION, ..Default::default() }.closed(), "hidden in a page");
        assert!(!Node { role: SECTION, ..Default::default() }.closed(), "hidden, but outside of one");
        let nodes = [node(0, "", &[1, 2]), node(SECTION, "Your bank", &[]), field(PASSWORD)];
        assert_eq!(around(&nodes).unwrap(), "");
        assert_eq!(around(&nodes[..2]), None);
    }
}
