//! The Chat workspace and Studio's AI panel (Cmd+I) share one conversation.
//! The user describes a visual, with pictures as references if they
//! like (attached, dropped on the panel or pasted), and the AI chosen under the box (ai.rs: Claude
//! Code, Codex, a model behind an API, local or not; its model picked there too) builds it through
//! Velo's tools: never on the live scene unless allowed, and each reply undoes in one step.
//! Replies are Markdown (markdown.rs); a reply's commands fold into one row that opens; a problem
//! is a card with what the provider said and a retry. Its parts follow shadcn's AI Elements
//! (Conversation, Message, Tool rows, Suggestions, Prompt Input with attachments) and RareUI (AI
//! Status's shimmering status, Web Search's typed-in text); its state is a Thinking Orb.
//! Conversations are kept in Velo's data folder, their pictures beside them.

mod scenes;

use crate::dock::Pane;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Instant;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Align, Align2, Color32, CornerRadius, FontId, Frame, Key, KeyboardShortcut, Label, Layout, Modifiers, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use velo_core::Project;

use crate::ai::{self, Event, Provider, Run, Tokens};
use crate::orb::{self, State};
use crate::shell::Tone;
use crate::theme::Theme;
use crate::{App, Workspace, icons, kit, markdown, widgets};

/// What the empty panel offers to try (and sends when clicked).
const EXAMPLES: [&str; 3] = ["A purple tunnel that pulses on the kick", "Neon kaleidoscope rings for a techno drop", "A slow liquid gradient for a chill set"];
const FILE: &str = "chats.json";
/// Conversations kept, newest first.
const KEEP: usize = 50;
/// What can go with a message: pictures.
const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum StepState {
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Step {
    id: String,
    label: String,
    state: StepState,
    /// What went wrong, for one that failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn all() -> usize {
    usize::MAX
}

/// A message the user sent: its words, and the pictures that went with it (older chats kept the
/// words alone).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Sent")]
pub struct Message {
    text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pictures: Vec<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scenes: Option<scenes::Scenes>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Sent {
    Words(String),
    Message {
        text: String,
        #[serde(default)]
        pictures: Vec<PathBuf>,
        #[serde(default)]
        scenes: Option<scenes::Scenes>,
    },
}

impl From<Sent> for Message {
    fn from(sent: Sent) -> Self {
        match sent {
            Sent::Words(text) => Message { text, ..Default::default() },
            Sent::Message { text, pictures, scenes } => Message { text, pictures, scenes },
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Item {
    User(Message),
    /// The AI's words; `shown` characters typed in so far (a reopened chat shows them all).
    Text {
        text: String,
        #[serde(skip, default = "all")]
        shown: usize,
    },
    /// A run of commands: one row that opens.
    Steps(Vec<Step>),
    Problem(String),
    /// Something about the conversation itself (another AI took over, it was stopped).
    Note(String),
    /// The end of a reply: how long it took, how many commands, how many tokens.
    End {
        seconds: u32,
        steps: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tokens: Option<Tokens>,
    },
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Conversation {
    title: String,
    provider: Provider,
    /// The CLI's session or thread: the next message carries on with it.
    session: Option<String>,
    /// A local model's messages so far.
    history: Vec<Value>,
    items: Vec<Item>,
    /// When it last changed (Unix seconds).
    updated: u64,
    #[serde(skip)]
    run: Option<Run>,
    #[serde(skip)]
    started: Option<Instant>,
    /// What the reply on its way used so far.
    #[serde(skip)]
    tokens: Option<Tokens>,
    /// How full the model's context is (tokens the conversation takes, and holds), as its CLI
    /// last said.
    context: Context,
    /// The account's usage limits, as its CLI last said them.
    #[serde(skip)]
    limits: Vec<ai::Limit>,
    /// The project before the last reply, and after it while nothing else changed it.
    #[serde(skip)]
    before: Option<Project>,
    /// Graphs changed by this reply, excluding concurrent edits in Studio.
    #[serde(skip)]
    edited: HashSet<String>,
    #[serde(skip)]
    after: Option<Project>,
}

/// How full a conversation's model context is: the tokens it takes now, and how many it holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Context {
    used: Option<u64>,
    window: Option<u64>,
}

/// What a worker found out for the panel.
enum News {
    /// A provider's test.
    Checked(Provider, Result<String, String>),
    /// An endpoint's models.
    Models(String, Result<Vec<String>, String>),
    /// The local servers answering, and their models.
    Found(Vec<(usize, Vec<String>)>),
    /// A picture read, as a texture (None: it can't be read).
    Thumb(PathBuf, Option<TextureHandle>),
}

#[derive(Default)]
pub struct Chat {
    chats: Vec<Conversation>,
    current: usize,
    pub draft: String,
    mentions: Vec<scenes::Link>,
    scene_menu: scenes::SceneMenu,
    pub scenes_hidden: bool,
    /// The pictures going with the next message.
    pub pictures: Vec<PathBuf>,
    /// Put the cursor in the box next frame (it was opened from the keyboard).
    pub focus: bool,
    /// V held down, as egui saw it: a paste's press never reaches it.
    v_down: bool,
    /// Send the draft next frame (`VELO_DEMO_CHAT`).
    pub send_now: bool,
    loaded: bool,
    /// Overrides to the default (expanded during work, folded afterwards).
    toggled: HashSet<(u64, usize, bool)>,
    /// When the typed-in text last moved.
    typed: Option<Instant>,
    /// The prompt bar's height last frame: the conversation scrolls under it.
    bar_h: f32,
    /// Scroll to the newest message next frame.
    jump: bool,
    /// Each item's height as last drawn, for the conversation and width they were drawn at.
    heights: ((usize, f32), Vec<f32>),
    /// Pictures as textures, by file (None: it can't be read).
    thumbs: HashMap<PathBuf, Option<TextureHandle>>,
    /// What the workers found, as it comes.
    news: Option<(Sender<News>, Receiver<News>)>,
    /// Each provider's last test, and the tests on their way.
    checks: Vec<(Provider, Result<String, String>)>,
    checking: Vec<Provider>,
    /// The endpoint's models, once asked for.
    models: Option<Result<Vec<String>, String>>,
    /// The local servers answering on their usual ports.
    found: Option<Vec<(usize, Vec<String>)>>,
    /// Codex's models (id, name), read when the box first shows and when the menu opens.
    codex_models: Vec<(String, String)>,
    /// Typed to narrow a long list of models.
    filter: String,
    /// The setup guide shows at the top of the conversation.
    pub guide: bool,
    /// An API key being typed (never kept: Save puts it in the system keychain).
    key: String,
    /// Whether the endpoint has a key in the keychain, looked up when the menu opens.
    has_key: Option<bool>,
    /// The chat last deleted, and where it was: its toast's Undo puts it back.
    deleted: Option<(usize, Conversation)>,
    /// Where the panel was last frame: pictures dropped there go with the next message.
    rect: Option<Rect>,
    /// Where the box was last frame: the effort's slider opens over it.
    composer: Option<Rect>,
}

impl Chat {
    #[cfg(test)]
    pub fn panel_rect(&self) -> Rect {
        self.rect.unwrap()
    }

    #[cfg(test)]
    pub fn offline(provider: Provider) -> Self {
        Self { loaded: true, checks: vec![(provider, Ok(String::new()))], codex_models: vec![("test".into(), "Test".into())], ..Default::default() }
    }

    fn check(&self, provider: Provider) -> Option<&Result<String, String>> {
        self.checks.iter().find(|c| c.0 == provider).map(|c| &c.1)
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// "now", "5 min", "3 h", "2 d".
fn ago(when: u64) -> String {
    match now().saturating_sub(when) {
        s if s < 60 => tr!("now").into(),
        s if s < 3600 => format!("{} min", s / 60),
        s if s < 86_400 => format!("{} h", s / 3600),
        s => format!("{} d", s / 86_400),
    }
}

/// The time the orbs and shimmers run on.
fn seconds() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Who answers, as the box shows it: "Claude Code · Opus 5.5", "Ollama · qwen2.5:14b" (Codex's
/// models by the names in its list).
fn who(prefs: &ai::Prefs, codex: &[(String, String)]) -> String {
    let mut prefs = prefs.clone();
    let p = prefs.provider;
    let name = match p {
        Provider::Local => ai::preset(&prefs.endpoint).map_or_else(|| ai::host(&prefs.endpoint), |i| ai::PRESETS[i].0.to_string()),
        p => p.name().to_string(),
    };
    match p.model(&mut prefs).trim() {
        "" => name,
        model => format!("{name} · {}", ai::model_name(model, codex)),
    }
}

/// Small text on lines with room between them (egui's own are tight).
fn small(t: &Theme, text: impl Into<String>) -> RichText {
    RichText::new(text).small().line_height(Some((t.text_sm * 1.45).round()))
}

/// Small monospaced text, as [`small`].
fn mono(t: &Theme, text: impl Into<String>) -> RichText {
    RichText::new(text).font(Theme::mono(t.text_xs)).line_height(Some((t.text_xs * 1.5).round()))
}

fn is_picture(path: &Path) -> bool {
    path.extension().is_some_and(|e| PICTURES.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn is_video(path: &Path) -> bool {
    path.extension().is_some_and(|e| velo_engine::media::MOVIES.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Where the pointer is, also while files are dragged in from another app: Windows sends no
/// pointer events then, the system says where it is.
fn pointer(ctx: &egui::Context) -> Option<Pos2> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut p = POINT::default();
        let (inner, ppp) = ctx.input(|i| (i.viewport().inner_rect, i.pixels_per_point));
        // SAFETY: an out-parameter the call fills
        if unsafe { GetCursorPos(&mut p) }.is_ok()
            && let Some(inner) = inner
        {
            return Some(pos2(p.x as f32 / ppp - inner.min.x, p.y as f32 / ppp - inner.min.y));
        }
    }
    ctx.input(|i| i.pointer.latest_pos())
}

/// What a problem asks the user to do, when Velo can tell.
fn help(provider: Provider, problem: &str) -> Option<String> {
    let p = problem.to_lowercase();
    if p.contains("isn't installed") {
        return Some(match provider {
            Provider::ClaudeCode => tr!("Install Claude Code (claude.com/claude-code), run claude auth login in a terminal and sign in, then send again.").into(),
            _ => tr!("Install Codex (npm install -g @openai/codex), run codex login once in a terminal, then send again.").into(),
        });
    }
    if ["authenticate", "oauth", "login", "log in", "sign in", "401", "unauthorized"].iter().any(|w| p.contains(w)) {
        return Some(match provider {
            Provider::ClaudeCode => tr!("Claude Code is signed out: run claude auth login in a terminal and sign in, then send again. The claude command signs in on its own: the Claude app's sign-in doesn't carry over.").into(),
            Provider::Codex => tr!("Codex is signed out: run codex login in a terminal, then send again.").into(),
            Provider::Local => tr!("The endpoint wants a key: paste it in the menu under the box (local models like Ollama and LM Studio need none).").into(),
        });
    }
    if provider == Provider::Local && (p.contains("connect") || p.contains("refused") || p.contains("didn't answer")) {
        return Some(tr!("Is the model running? Start Ollama (ollama serve) or LM Studio's server, and check the endpoint in the menu under the box.").into());
    }
    None
}

fn clock_label(ui: &Ui, t: &Theme, at: Pos2, elapsed: u64) -> f32 {
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    ui.painter().text(at, Align2::RIGHT_CENTER, format!("{}:{:02}", elapsed / 60, elapsed % 60), Theme::mono(t.text_sm), t.fg_muted).left() - t.pad
}

// Sweep a narrow highlight over the existing glyphs without laying out a new font job per frame.
fn shimmer(ui: &Ui, t: &Theme, at: Pos2, right: f32, text: &str) {
    let (words, _) = kit::fit_text(ui.painter(), at, Align2::LEFT_CENTER, text, t.body(), t.fg_muted, right - at.x);
    if t.motion > 0.0 && ui.is_rect_visible(words) {
        let x = words.left() - 24.0 + (seconds() * 0.6).fract() as f32 * (words.width() + 48.0);
        for (width, intensity) in [(42.0, 0.25), (24.0, 0.5), (10.0, 0.9)] {
            let clip = Rect::from_center_size(pos2(x, at.y), vec2(width, words.height() + 4.0));
            kit::fit_text(&ui.painter_at(clip), at, Align2::LEFT_CENTER, text, t.body(), t.fg_text.gamma_multiply(intensity), right - at.x);
        }
        kit::animate(ui.ctx());
    }
}

impl Conversation {
    /// The command running in the reply on its way, if any.
    fn running_step(&self) -> Option<&Step> {
        self.run.as_ref()?;
        match self.items.last() {
            Some(Item::Steps(steps)) => steps.iter().rev().find(|s| s.state == StepState::Running),
            _ => None,
        }
    }

    /// Takes in what a reply said; true once it's done.
    fn take(&mut self) -> bool {
        let Some(run) = &self.run else { return false };
        let (mut events, mut done) = (Vec::new(), false);
        loop {
            match run.events.try_recv() {
                Ok(e) => events.push(e),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    done = true;
                    break;
                }
            }
        }
        for event in events {
            match event {
                Event::Session(id) => self.session = Some(id),
                Event::History(h) => self.history = h,
                Event::Usage(more) => *self.tokens.get_or_insert_default() += more,
                Event::Context { used, window } => {
                    self.context.used = used.or(self.context.used);
                    self.context.window = window.or(self.context.window);
                }
                Event::Limit(limit) => {
                    self.limits.retain(|l| l.window != limit.window);
                    self.limits.push(limit);
                }
                Event::Text(text) => self.items.push(Item::Text { text, shown: 0 }),
                Event::Tool(id, label) => {
                    let step = Step { id, label, state: StepState::Running, error: None };
                    match self.items.last_mut() {
                        Some(Item::Steps(steps)) => steps.push(step),
                        _ => self.items.push(Item::Steps(vec![step])),
                    }
                }
                Event::ToolDone(id, error) => {
                    let step = self.items.iter_mut().rev().filter_map(|i| if let Item::Steps(s) = i { Some(s) } else { None }).flatten().find(|s| s.id == id);
                    if let Some(step) = step {
                        step.state = if error.is_none() { StepState::Done } else { StepState::Failed };
                        // a shader's errors can run long: the start says what's wrong
                        step.error = error.map(|e| if e.chars().count() > 600 { format!("{}…", e.chars().take(600).collect::<String>()) } else { e });
                    }
                }
                // a failed reply says it once as text and once as the result
                Event::Problem(p) => {
                    if matches!(self.items.last(), Some(Item::Text { text, .. }) if *text == p) {
                        self.items.pop();
                    }
                    self.items.push(Item::Problem(p));
                }
            }
        }
        done
    }

    /// Where the last message is.
    fn last_message(&self) -> Option<usize> {
        self.items.iter().rposition(|i| matches!(i, Item::User(_)))
    }

    /// The items of the last reply (after the last message).
    fn last_reply(&self) -> &[Item] {
        &self.items[self.last_message().map_or(0, |i| i + 1)..]
    }

    /// The last message, to send again, once its reply has ended badly: a problem, or a
    /// command that failed.
    fn retry(&self) -> Option<&Message> {
        let failed = |i: &Item| matches!(i, Item::Problem(_)) || matches!(i, Item::Steps(steps) if steps.iter().any(|s| s.state == StepState::Failed));
        if self.run.is_some() || !self.last_reply().iter().any(failed) {
            return None;
        }
        self.items.iter().rev().find_map(|i| if let Item::User(m) = i { Some(m) } else { None })
    }
}

impl App {
    fn chats_file() -> Option<PathBuf> {
        crate::files::data_dir().map(|d| d.join(FILE))
    }

    /// The conversations from last time, once.
    fn load_chats(&mut self) {
        if std::mem::replace(&mut self.chat.loaded, true) {
            return;
        }
        let Some(file) = Self::chats_file() else { return };
        let Ok(text) = std::fs::read_to_string(&file) else { return };
        match serde_json::from_str::<Vec<Conversation>>(&text) {
            Ok(chats) => self.chat.chats = chats,
            // one Velo can't read stays as it was, beside the new one
            Err(_) => {
                let _ = std::fs::rename(&file, file.with_extension("json.bak"));
            }
        }
    }

    fn save_chats(&self) {
        if !self.chat.loaded {
            return;
        }
        let keep: Vec<&Conversation> = self.chat.chats.iter().filter(|c| !c.items.is_empty()).take(KEEP).collect();
        let (file, text) = (Self::chats_file(), serde_json::to_string(&keep));
        // the pictures nothing shows any more go: no conversation, not the draft, not the chat
        // an Undo can bring back
        let chats = self.chat.chats.iter().chain(self.chat.deleted.as_ref().map(|d| &d.1));
        let sent = chats.flat_map(|c| &c.items).filter_map(|i| if let Item::User(m) = i { Some(&m.pictures) } else { None }).flatten();
        let kept: HashSet<PathBuf> = sent.chain(&self.chat.pictures).cloned().collect();
        let now = std::time::SystemTime::now();
        // written and pruned on the writing thread (a long history fsynced in a frame)
        crate::files::background(move || {
            if let (Some(file), Ok(text)) = (file, text) {
                let _ = crate::files::write_file(&file, text.as_bytes());
            }
            for file in std::fs::read_dir(ai::pictures_dir()).into_iter().flatten().flatten() {
                // (one kept since this was asked is a picture just attached)
                let older = file.metadata().and_then(|m| m.modified()).is_ok_and(|at| at < now);
                if older && !kept.contains(&file.path()) {
                    let _ = std::fs::remove_file(file.path());
                }
            }
        });
    }

    /// The conversation on screen (there's always one).
    fn conversation(&mut self) -> &mut Conversation {
        if self.chat.chats.is_empty() {
            self.chat.chats.push(Conversation { provider: self.settings.ai.provider, ..Default::default() });
        }
        self.chat.current = self.chat.current.min(self.chat.chats.len() - 1);
        &mut self.chat.chats[self.chat.current]
    }

    /// A fresh conversation, first in the list (an empty one is reused).
    fn new_chat(&mut self) {
        self.load_chats();
        if !self.chat.chats.first().is_some_and(|c| c.items.is_empty()) {
            self.chat.chats.insert(0, Conversation { provider: self.settings.ai.provider, ..Default::default() });
        }
        self.chat.current = 0;
        self.chat.guide = false;
        self.chat.focus = true;
    }

    pub(crate) fn busy(&self) -> bool {
        self.chat.chats.iter().any(|c| c.run.is_some())
    }

    /// The orb's state: waiting, thinking, reading or looking, listening, or changing things.
    fn orb_state(&self) -> State {
        match self.chat.chats.iter().find(|c| c.run.is_some()) {
            None => State::Breathing,
            Some(c) => match c.running_step().map(|s| s.label.as_str()) {
                None => State::Working,
                Some("listen") => State::Listening,
                // operators have dotted ids; the rest reads the project or looks at the preview
                Some(label) if label.split_whitespace().next().is_some_and(|op| op.contains('.')) => State::Composing,
                Some(_) => State::Searching,
            },
        }
    }

    /// Keep a snapshot on the message so Retry cannot pick up a different selection.
    fn send_draft(&mut self, ctx: &egui::Context) {
        let scenes = scenes::Scenes::capture(&self.session, self.chat.draft.trim(), &self.chat.mentions);
        let message = Message { text: self.chat.draft.trim().to_owned(), pictures: self.chat.pictures.clone(), scenes: Some(scenes) };
        if self.chat_send(ctx, message) {
            self.chat.draft.clear();
            self.chat.pictures.clear();
            self.chat.mentions.clear();
        }
    }

    fn chat_send(&mut self, ctx: &egui::Context, mut message: Message) -> bool {
        if message.text.is_empty() || self.busy() {
            return false;
        }
        let scenes = message.scenes.get_or_insert_with(|| scenes::Scenes::capture(&self.session, &message.text, &[]));
        if let Some(name) = scenes.missing(&self.session.project) {
            self.say(Tone::Error, tr!("Scene no longer available: {}. Remove the mention or choose another scene.", name));
            return false;
        }
        let prompt = scenes.prompt(&message.text);
        self.load_chats();
        self.settings.agent.enabled = true;
        let prefs = self.settings.ai.clone();
        let project = self.session.project.clone();
        let c = self.conversation();
        // another AI doesn't know what this one said: it starts fresh, the conversation stays
        if c.provider != prefs.provider && (c.session.is_some() || !c.history.is_empty()) {
            c.items.push(Item::Note(tr!("{} takes over: it doesn't see what was said before.", prefs.provider.name())));
            (c.session, c.history) = (None, Vec::new());
        }
        c.provider = prefs.provider;
        if c.title.is_empty() {
            c.title = message.text.chars().take(48).collect();
        }
        let pictures = message.pictures.clone();
        c.items.push(Item::User(message));
        // a model that doesn't look at pictures gets the words alone
        let pictures = if pictures.is_empty() || prefs.provider.sees_images(&prefs) {
            pictures
        } else {
            c.items.push(Item::Note(tr!("{} doesn't look at pictures: they weren't sent.", who(&prefs, &[]))));
            Vec::new()
        };
        c.updated = now();
        match ai::start(&prefs, prefs.provider, &prompt, &pictures, c.session.as_deref(), c.history.clone(), ctx.clone()) {
            Ok(run) => {
                c.edited.clear();
                c.run = Some(run);
                c.started = Some(Instant::now());
                (c.before, c.after) = (Some(project), None);
            }
            Err(e) => {
                c.items.push(Item::Problem(e));
                c.items.push(Item::End { seconds: 0, steps: 0, tokens: None });
            }
        }
        // the newest conversation first
        let current = self.chat.current;
        if current > 0 {
            let c = self.chat.chats.remove(current);
            self.chat.chats.insert(0, c);
            self.chat.current = 0;
        }
        self.chat.guide = false;
        self.chat.jump = true;
        self.save_chats();
        true
    }

    /// Compare each panel call separately to exclude references, selections,
    /// other clients and manual edits made while the AI was thinking.
    pub(crate) fn track_reply_edits(&mut self, before: &Project) {
        let Some(reply) = self.chat.chats.iter_mut().find(|c| c.run.is_some()) else { return };
        let original: HashMap<_, _> = before.graphs().map(|scene| (&scene.id, scene)).collect();
        for scene in self.session.project.graphs() {
            if !original.get(&scene.id).is_some_and(|&old| std::ptr::eq(old, scene) || old == scene) {
                reply.edited.insert(scene.id.clone());
            }
        }
    }

    /// Takes in what the reply on its way said (every frame, the panel open or not).
    pub fn chat_poll(&mut self) {
        let Some(i) = self.chat.chats.iter().position(|c| c.run.is_some()) else { return };
        if !self.chat.chats[i].take() {
            return;
        }
        // The layout is part of the edit, before recording the undo snapshot.
        let edited = std::mem::take(&mut self.chat.chats[i].edited);
        for id in edited {
            if let Some(scene) = self.session.project.scene(&id)
                && !scene.nodes.is_empty()
                && self.chat.chats[i].before.as_ref().is_some_and(|p| p.scene(&id) != Some(scene))
            {
                self.arrange_after_reply(&id);
            }
        }
        let project = self.session.project.clone();
        let c = &mut self.chat.chats[i];
        c.run = None;
        for item in &mut c.items {
            if let Item::Steps(steps) = item {
                steps.iter_mut().filter(|s| s.state == StepState::Running).for_each(|s| s.state = StepState::Done);
            }
        }
        let reply = c.last_reply();
        let steps = reply.iter().map(|i| if let Item::Steps(s) = i { s.len() } else { 0 }).sum();
        if !reply.iter().any(|i| matches!(i, Item::Text { .. } | Item::Problem(_))) {
            c.items.push(Item::Problem(tr!("{} stopped without an answer.", c.provider.name())));
        }
        c.items.push(Item::End { seconds: c.started.take().map_or(0, |s| s.elapsed().as_secs() as u32), steps, tokens: c.tokens.take() });
        c.updated = now();
        // what the reply changed, undoable as a whole while nothing else changes
        if c.before.as_ref().is_some_and(|b| *b != project) {
            c.after = Some(project);
        }
        self.session.close_merge();
        self.save_chats();
    }

    /// Takes back everything the last reply of conversation `i` changed.
    fn undo_reply(&mut self, i: usize) {
        let Some(before) = self.chat.chats.get_mut(i).and_then(|c| c.before.take()) else { return };
        self.chat.chats[i].after = None;
        self.session.close_merge();
        for _ in 0..64 {
            if self.session.project == before || self.session.run("edit.undo", json!({})).is_err() {
                break;
            }
        }
    }

    // ---- pictures ----------------------------------------------------------------------------

    /// A picture goes with the next message.
    fn chat_attach(&mut self, picture: Result<image::DynamicImage, String>, name: &str) {
        match picture.and_then(ai::keep_picture) {
            Ok(path) if !self.chat.pictures.contains(&path) => self.chat.pictures.push(path),
            Ok(_) => {}
            Err(e) => self.say(Tone::Error, tr!("Couldn't attach {}: {}", name, e)),
        }
        self.chat.focus = true;
    }

    /// Pictures from files go with the next message (shrunk, kept in Velo's data folder); a video
    /// goes as its path in the words, for the AI to look at with video_frames.
    pub fn chat_attach_files(&mut self, files: &[PathBuf]) {
        for file in files {
            if is_video(file) {
                let path = file.display().to_string();
                if !self.chat.draft.contains(&path) {
                    let gap = if self.chat.draft.is_empty() || self.chat.draft.ends_with('\n') { "" } else { "\n" };
                    self.chat.draft.push_str(&format!("{gap}{path}\n"));
                }
                self.chat.focus = true;
                continue;
            }
            let name = file.file_name().map_or_else(|| file.display().to_string(), |n| n.to_string_lossy().to_string());
            self.chat_attach(image::open(file).map_err(|e| e.to_string()), &name);
        }
    }

    /// Files dropped on the window: the pictures dropped on the open AI panel go with the next
    /// message; the rest is for the canvas.
    pub fn chat_take_drop(&mut self, ctx: &egui::Context, dropped: Vec<PathBuf>) -> Vec<PathBuf> {
        let visible = self.workspace == Workspace::Chat || (self.workspace == Workspace::Studio && self.settings.panels.chat);
        if dropped.is_empty() || !visible || !self.chat.rect.zip(pointer(ctx)).is_some_and(|(r, p)| r.contains(p)) {
            return dropped;
        }
        let (pictures, rest): (Vec<PathBuf>, Vec<PathBuf>) = dropped.into_iter().partition(|p| is_picture(p) || is_video(p));
        self.chat_attach_files(&pictures);
        rest
    }

    /// A picture as a texture, made once on a worker (None: not read yet, gone or broken).
    fn thumb(&mut self, ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
        if let Some(thumb) = self.chat.thumbs.get(path) {
            return thumb.clone();
        }
        self.chat.thumbs.insert(path.to_path_buf(), None);
        let (path, loader) = (path.to_path_buf(), ctx.clone());
        self.chat_work(ctx, move || {
            let thumb = image::open(&path).ok().map(|picture| {
                let picture = picture.thumbnail(320, 320).to_rgba8();
                let image = egui::ColorImage::from_rgba_unmultiplied([picture.width() as usize, picture.height() as usize], &picture);
                loader.load_texture(path.to_string_lossy(), image, egui::TextureOptions::LINEAR)
            });
            News::Thumb(path, thumb)
        });
        None
    }

    // ---- what workers find out ---------------------------------------------------------------

    fn chat_work(&mut self, ctx: &egui::Context, job: impl FnOnce() -> News + Send + 'static) {
        let tx = self.chat.news.get_or_insert_with(channel).0.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    /// Tries a provider (installed and signed in, its endpoint answering); for an endpoint,
    /// asks for its models too.
    fn chat_check(&mut self, ctx: &egui::Context, provider: Provider) {
        if provider == Provider::Local {
            self.chat_models(ctx);
        }
        if self.chat.checking.contains(&provider) {
            return;
        }
        self.chat.checking.push(provider);
        let prefs = self.settings.ai.clone();
        self.chat_work(ctx, move || News::Checked(provider, ai::check(&prefs, provider)));
    }

    fn chat_models(&mut self, ctx: &egui::Context) {
        self.chat.models = None;
        let endpoint = self.settings.ai.endpoint.clone();
        self.chat_work(ctx, move || {
            let models = ai::models(&endpoint);
            News::Models(endpoint, models)
        });
    }

    fn chat_news(&mut self) {
        let Some((_, rx)) = &self.chat.news else { return };
        let news: Vec<News> = rx.try_iter().collect();
        for n in news {
            match n {
                News::Checked(p, result) => {
                    self.chat.checking.retain(|c| *c != p);
                    self.chat.checks.retain(|c| c.0 != p);
                    self.chat.checks.push((p, result));
                }
                News::Models(endpoint, models) if endpoint == self.settings.ai.endpoint => {
                    // no model chosen yet: the first it offers
                    let ai = &mut self.settings.ai;
                    if let (Ok(list), true) = (&models, ai.model.trim().is_empty())
                        && let Some(first) = list.first()
                    {
                        ai.model = first.clone();
                        ai.sees_images = ai::sees(first);
                    }
                    self.chat.models = Some(models);
                }
                News::Models(..) => {}
                News::Found(found) => self.chat.found = Some(found),
                News::Thumb(path, texture) => {
                    self.chat.thumbs.insert(path, texture);
                }
            }
        }
    }

    /// The top bar's button for this panel: a small orb.
    pub fn chat_toggle(&mut self, ui: &mut Ui, t: &Theme) {
        let size = t.control_h;
        let (rect, r) = ui.allocate_exact_size(vec2(size, size), Sense::click());
        let k = kit::hover(ui, t, &r);
        let open = self.settings.panels.chat;
        if open || k > 0.0 {
            ui.painter().rect_filled(rect, t.radius_sm, if open { t.bg_control } else { t.bg_control.gamma_multiply(k) });
        }
        let ink = if open || self.busy() { t.accent } else { t.fg_muted };
        orb::paint(ui.painter(), rect.center(), size - 6.0, self.orb_state(), seconds(), ink);
        if r.on_hover_text(self.tip(tr!("AI: describe a visual"), "app.chat")).clicked() {
            self.command("app.chat");
        }
    }

    pub(crate) fn chat_monitor(&mut self, ui: &mut Ui, t: &Theme) {
        kit::region(ui);
        kit::bar(ui, t, |ui| self.chat_monitor_bar(ui, t));
        self.preview_overrides(ui, t);
        self.paint_preview(ui, t, ui.available_rect_before_wrap());
    }

    /// Selecting a scene to preview leaves the one on air playing until Launch.
    fn chat_monitor_bar(&mut self, ui: &mut Ui, t: &Theme) {
        let live = self.live.as_ref().and_then(|l| l.live_scene());
        let shown = self.session.active().filter(|s| s.id != velo_core::SHARED).or_else(|| live.and_then(|id| self.session.project.scene(id)));
        let on_air = shown.is_some_and(|s| Some(s.id.as_str()) == live);
        let (what, color) = if on_air { (tr!("LIVE"), t.accent) } else { (tr!("PREVIEW"), t.fg_muted) };
        let title = ui.max_rect().with_max_x(ui.max_rect().right() - 84.0);
        Pane::Output.handle(ui, title);
        ui.add(Label::new(RichText::new(what).font(Theme::mono(t.text_xs)).color(color)).selectable(false));
        let Some(scene) = shown else { return };
        let width = (ui.available_width() - 84.0).max(1.0);
        ui.add_sized(vec2(width, t.control_h), Label::new(RichText::new(&scene.name).color(t.fg_text)).selectable(false).truncate());
        let launch = !on_air && scene.layer == velo_core::Layer::Scene;
        let armed = self.live.as_ref().and_then(|l| l.armed(&scene.id));
        kit::right(ui, |ui| {
            if launch {
                let r = kit::icon_button(ui, t, icons::PLAY, &self.tip(tr!("Launch"), "stage.launch"), armed.is_some());
                if !self.learnable(ui, &r, &velo_core::Target::LaunchSelected) && r.clicked() {
                    self.command("stage.launch");
                }
                if let Some(progress) = armed {
                    widgets::countdown(ui, t, progress);
                }
            } else {
                let c = self.session.project.canvas;
                ui.label(RichText::new(format!("{}×{}", c.width, c.height)).font(Theme::mono(t.text_xs)).color(t.fg_muted));
            }
        });
    }

    /// The panel: the conversation, scrolling under a floating prompt bar.
    pub fn chat_panel(&mut self, ui: &mut Ui) {
        self.chat_undo_delete();
        self.load_chats();
        self.chat_news();
        // the provider chosen is tried once: whether it's ready shows while the chat is empty
        let provider = self.settings.ai.provider;
        if self.chat.check(provider).is_none() && !self.chat.checking.contains(&provider) {
            self.chat_check(ui.ctx(), provider);
        }
        self.chat.rect = Some(ui.max_rect());
        let t = self.theme.clone();
        let state = self.orb_state();
        let title = self.conversation().title.clone();
        kit::region(ui);
        kit::bar(ui, &t, |ui| {
            if self.workspace == Workspace::Chat
                && self.chat.scenes_hidden
                && ui.ctx().content_rect().width() >= 820.0
                && kit::panel_toggle(ui, &t, icons::SIDEBAR_SIMPLE, 0.0, &self.tip(tr!("Show or hide the scenes"), "app.toggle_scenes"), false).clicked()
            {
                self.command("app.toggle_scenes");
            }
            let title_area = ui.available_rect_before_wrap();
            let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            orb::paint(ui.painter(), rect.center(), 24.0, state, seconds(), t.accent);
            kit::right(ui, |ui| {
                let side = self.dock_edge(Pane::Chat);
                if let Some(edge) = side.picker(ui, &t) {
                    self.dock_chat(edge);
                }
                if self.workspace == Workspace::Studio && kit::icon_button(ui, &t, side.caret(), &self.tip(tr!("Hide the AI"), "app.chat"), false).clicked() {
                    self.settings.panels.chat = false;
                }
                if kit::icon_button(ui, &t, icons::PLUS, tr!("New chat"), false).clicked() {
                    self.new_chat();
                }
                let history = kit::icon_button(ui, &t, icons::CHATS, tr!("Chats"), false);
                kit::menu(&t, &history).width(300.0).show(|ui| self.chats_menu(ui, &t));
                let name = if title.is_empty() { tr!("New chat").to_string() } else { title.clone() };
                let handle = title_area.with_max_x(ui.available_rect_before_wrap().right());
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(Label::new(RichText::new(name).color(t.fg_text)).selectable(false).truncate()));
                Pane::Chat.handle(ui, handle);
            });
        });
        let area = ui.available_rect_before_wrap();
        // Keep messages and the composer on the same readable column, even on a wide display.
        let wide = area.width() >= 440.0;
        let short = area.height() <= 360.0;
        let bottom = if wide && !short { 20.0 } else { t.pad };
        let inset = if wide { ((area.width() - 820.0) * 0.5).max((area.width() * 0.04).min(32.0)) } else { t.pad };

        let bar_h = if self.chat.bar_h > 0.0 { self.chat.bar_h } else { 96.0 };
        let bar_top = area.bottom() - bottom - bar_h;
        // the conversation, under the prompt bar
        // a conversation follows its newest message; a new chat reads from the top
        let empty = self.conversation().items.is_empty();
        let scroll = egui::ScrollArea::vertical().id_salt(("chat", self.chat.current)).auto_shrink(false).stick_to_bottom(!empty);
        let jump = std::mem::take(&mut self.chat.jump);
        let mut actions = Actions::default();
        if std::mem::take(&mut self.chat.send_now) {
            self.send_draft(ui.ctx());
        }
        let out = ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            // Scroll the full panel, inset only the message column.
            ui.spacing_mut().scroll.floating = true;
            scroll.show(ui, |ui| {
                ui.add_space(if wide { 20.0 } else { 12.0 });
                let column = ui.available_rect_before_wrap().shrink2(vec2(inset, 0.0));
                ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                    ui.set_width(column.width());
                    ui.spacing_mut().item_spacing.y = 10.0;
                    self.conversation_ui(ui, &t, state, &mut actions);
                    ui.add_space(
                        bar_h
                            + bottom
                            + if short {
                                8.0
                            } else if wide {
                                22.0
                            } else {
                                16.0
                            },
                    );
                    // the end of the conversation, to scroll to
                    let end = ui.allocate_response(vec2(1.0, 1.0), Sense::hover());
                    if jump {
                        end.scroll_to_me(Some(Align::BOTTOM));
                    }
                });
            })
        });
        let scrolled = out.inner;
        let at_bottom = scrolled.state.clamped_offset().y + scrolled.inner_rect.height() >= scrolled.content_size.y - 4.0;
        // the fade: the conversation melts into the panel's color above the box
        let painter = ui.painter_at(area.shrink2(vec2(inset, 0.0)));
        let fade = Rect::from_min_max(pos2(area.left(), bar_top - if short { 16.0 } else { 26.0 }), pos2(area.right(), bar_top));
        let mut mesh = egui::Mesh::default();
        for (p, c) in [(fade.left_top(), Color32::TRANSPARENT), (fade.right_top(), Color32::TRANSPARENT), (fade.right_bottom(), t.bg_panel), (fade.left_bottom(), t.bg_panel)] {
            mesh.colored_vertex(p, c);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(egui::Shape::mesh(mesh));
        painter.rect_filled(Rect::from_min_max(pos2(area.left(), bar_top), area.max), 0, t.bg_panel);
        // back to the newest message (AI Elements' scroll button)
        if !at_bottom {
            let at = pos2(area.center().x, bar_top - 22.0);
            let r = ui.interact(Rect::from_center_size(at, vec2(28.0, 28.0)), egui::Id::unique("chat-bottom"), Sense::click());
            let k = kit::hover(ui, &t, &r);
            painter.circle(at, 14.0, Theme::mix(t.bg_card, t.bg_control, k), Stroke::new(1.0, t.line));
            arrow(&painter, at, t.fg_text, true);
            if r.on_hover_text(tr!("Newest message")).clicked() {
                self.chat.jump = true;
            }
        }
        // the prompt bar, floating at the bottom
        let bar = Rect::from_min_max(pos2(area.left() + inset, bar_top), pos2(area.right() - inset, area.bottom() - bottom));
        let mut child = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::top_down(Align::Min)));
        self.prompt_bar(&mut child, &t);
        self.chat.bar_h = child.min_rect().height();
        if (self.chat.bar_h - bar_h).abs() > 0.5 {
            ui.ctx().request_discard("chat prompt height changed");
        }
        // pictures dragged in from another app: the panel says it takes them
        let panel = ui.max_rect();
        if ui.ctx().input(|i| !i.raw.hovered_files.is_empty()) && pointer(ui.ctx()).is_some_and(|p| panel.contains(p)) {
            let over = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("chat-drop")));
            let zone = panel.shrink(8.0);
            over.rect_filled(zone, t.radius_md, t.bg_panel.gamma_multiply(0.94));
            over.rect_stroke(zone, t.radius_md, Stroke::new(1.5, t.accent), StrokeKind::Inside);
            kit::icon_at(&over, zone.center() - vec2(0.0, 16.0), icons::IMAGES, 28.0, t.accent);
            over.text(zone.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, tr!("Drop pictures to send with your message"), t.body(), t.fg_text);
            ui.ctx().request_repaint();
        }
        self.apply(ui.ctx(), actions);
    }

    /// The empty chat: the orb, what it does, suggestions, and whether the AI chosen is ready.
    fn empty_ui(&mut self, ui: &mut Ui, t: &Theme, state: State, actions: &mut Actions) {
        ui.add_space(t.pad * 3.0);
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
            orb::paint(ui.painter(), rect.center(), 52.0, state, seconds(), t.fg_text);
            ui.add_space(t.gap);
            ui.label(RichText::new(tr!("Describe a visual")).size(t.text_lg).color(t.fg_text));
            let hint = if self.workspace == Workspace::Chat {
                tr!("Start a new scene or tell the AI what to change in this one. Attach a reference image or try a prompt below.")
            } else {
                tr!("The AI builds it in a new scene that moves with the music, from Velo's own nodes. Attach pictures as references. Each reply undoes in one step.")
            };
            ui.label(small(t, hint).color(t.fg_muted));
        });
        ui.add_space(t.pad);
        ui.spacing_mut().item_spacing.y = 6.0;
        for example in EXAMPLES {
            let text = crate::i18n::t(example);
            if suggestion(ui, t, text).clicked() {
                actions.send = Some(Message { text: text.to_string(), pictures: std::mem::take(&mut self.chat.pictures), scenes: None });
            }
        }
        ui.add_space(t.pad);
        // who answers, and whether it's ready
        let provider = self.settings.ai.provider;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            match self.chat.check(provider) {
                None => {
                    ui.add(egui::Spinner::new().size(12.0));
                    ui.label(small(t, tr!("Trying {}…", who(&self.settings.ai, &self.chat.codex_models))).color(t.fg_muted));
                }
                Some(result) => {
                    let (dot, said) = match result {
                        Ok(s) => (t.lit(Theme::TONE_DONE), s),
                        Err(e) => (t.error, e),
                    };
                    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 3.5, dot);
                    ui.label(small(t, who(&self.settings.ai, &self.chat.codex_models)).color(t.fg_text));
                    ui.add(Label::new(small(t, said).color(t.fg_muted)).wrap());
                }
            }
        });
        kit::animate(ui.ctx()); // the big orb breathes
    }

    /// The messages, the guide or the empty state, and the status of a reply on its way.
    fn conversation_ui(&mut self, ui: &mut Ui, t: &Theme, state: State, actions: &mut Actions) {
        let empty = self.conversation().items.is_empty();
        let current = self.chat.current;
        if empty {
            self.empty_ui(ui, t, state, actions);
        }
        if self.chat.guide || (empty && matches!(self.chat.check(self.settings.ai.provider), Some(Err(_)))) {
            self.guide_ui(ui, t, actions);
        }
        // the conversation's pictures, as textures
        let ctx = ui.ctx().clone();
        let paths: Vec<PathBuf> = self.chat.chats[current].items.iter().filter_map(|i| if let Item::User(m) = i { Some(m.pictures.clone()) } else { None }).flatten().collect();
        let thumbs: HashMap<PathBuf, Option<TextureHandle>> = paths.into_iter().map(|p| (p.clone(), self.thumb(&ctx, &p))).collect();
        // the typed-in text moves at ~90 characters a second, faster when far behind
        let dt = self.chat.typed.replace(Instant::now()).map_or(0.0, |at| at.elapsed().as_secs_f32()).min(0.1);
        let width = ui.available_width();
        let changed = self.chat.chats[current].after.as_ref().is_some_and(|a| *a == self.session.project);
        let project = &self.session.project;
        let c = &mut self.chat.chats[current];
        let toggled = &mut self.chat.toggled;
        let last_end = c.items.iter().rposition(|i| matches!(i, Item::End { .. }));
        let last_message = c.last_message();
        let retry = c.retry().cloned();
        // a reply that ended in a problem offers its retry on the problem's card
        let retry_on_card = c.last_reply().iter().any(|i| matches!(i, Item::Problem(_)));
        let provider = c.provider;
        let (mut typing, mut said) = (false, false);
        // an item out of view isn't laid out: its height as last drawn stands in (the newest
        // ones, still changing, always are)
        let (view, count) = (ui.clip_rect(), c.items.len());
        let heights = &mut self.chat.heights;
        if heights.0 != (current, width) || heights.1.len() > count {
            *heights = ((current, width), Vec::new());
        }
        for (n, item) in c.items.iter_mut().enumerate() {
            said = !matches!(item, Item::User(_)) && (said || matches!(item, Item::Text { .. }));
            let top = ui.cursor().top();
            let settled = n + 3 < count && !matches!(item, Item::Text { text, shown } if *shown < text.len() && *shown < text.chars().count());
            if let Some(&h) = heights.1.get(n).filter(|&&h| settled && (top > view.bottom() || top + h < view.top())) {
                ui.add_space(h);
                continue;
            }
            match item {
                Item::User(message) => {
                    if n > 0 {
                        ui.add_space(16.0);
                    }
                    if !message.pictures.is_empty() {
                        ui.with_layout(Layout::right_to_left(Align::Min).with_main_wrap(true), |ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for p in message.pictures.iter().rev() {
                                picture(ui, t, thumbs.get(p).cloned().flatten().as_ref(), 72.0);
                            }
                        });
                    }
                    user_bubble(ui, t, message);
                    ui.add_space(8.0);
                }
                Item::Text { text, shown } => {
                    let total = text.chars().count();
                    if typing {
                        *shown = 0; // one text types in at a time, in order
                    } else if *shown < total {
                        let behind = (total - *shown) as f32;
                        *shown = (*shown + ((90.0 + behind * 2.0) * dt).ceil() as usize).min(total);
                        typing = true;
                    }
                    if *shown > 0 {
                        let visible: String = if *shown >= total { text.clone() } else { text.chars().take(*shown).collect() };
                        actions.copied |= markdown::show(ui, t, &visible, (current, n));
                    }
                }
                Item::Steps(steps) => {
                    let live = c.run.is_some() && n + 1 == count;
                    let elapsed = c.started.filter(|_| live).map(|start| start.elapsed().as_secs());
                    let key = (c.updated, n, live);
                    let id = ui.scope_id().with(("steps", current, n, steps.first().map(|s| &s.id)));
                    let mut fold = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, live);
                    fold.set_open(live ^ toggled.contains(&key));
                    let progress = fold.openness(ui.ctx());
                    if steps_row(ui, t, steps, progress, project, elapsed).clicked() {
                        if !toggled.insert(key) {
                            toggled.remove(&key);
                        }
                        fold.toggle(ui);
                    }
                    fold.show_body_unindented(ui, |ui| {
                        ui.set_opacity(progress);
                        let list = Frame::new().inner_margin(egui::Margin { left: 25, right: 4, top: 0, bottom: 2 }).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            for step in steps.iter() {
                                step_line(ui, t, step, project);
                            }
                        });
                        let rect = list.response.rect;
                        ui.painter().vline(rect.left() + 16.0, rect.y_range(), Stroke::new(1.0, Theme::mix(t.line, t.accent, if live { 0.4 } else { 0.0 })));
                    });
                }
                Item::Problem(text) => {
                    let last = last_message.is_some_and(|m| n > m);
                    let card = problem_card(ui, t, provider, text, retry.is_some() && last);
                    if card.retry {
                        actions.send = retry.clone();
                    }
                    actions.terminal |= card.terminal;
                    if card.copy {
                        ui.ctx().copy_text(text.clone());
                        actions.copied = true;
                    }
                }
                Item::Note(text) => {
                    ui.vertical_centered(|ui| ui.add(Label::new(small(t, text.as_str()).italics().color(t.fg_muted)).wrap()));
                }
                Item::End { seconds, steps, tokens } => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        // how long, how many commands, what it used: one strip, its parts apart
                        let mut parts = vec![(Some(icons::TIMER), format!("{seconds} s"), String::new(), tr!("How long the reply took").to_string())];
                        if *steps > 0 {
                            parts.push((Some(icons::LIGHTNING), steps.to_string(), (if *steps == 1 { tr!("step") } else { tr!("steps") }).into(), tr!("The commands it ran in Velo").into()));
                        }
                        let buttons = 2.0 + if said { 26.0 } else { 0.0 } + if Some(n) == last_end { 150.0 } else { 0.0 };
                        strip(ui, t, &parts, ui.available_width() - buttons);
                        kit::right(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            if said && quiet(ui, t, Some(icons::COPY), "").on_hover_text(tr!("Copy the reply")).clicked() {
                                actions.copy = Some((current, n));
                            }
                            // a reply whose command failed: the same message once more
                            if let Some(m) = retry.as_ref().filter(|_| Some(n) == last_end && !retry_on_card)
                                && quiet(ui, t, Some(icons::ARROW_CLOCKWISE), tr!("Retry")).on_hover_text(tr!("Send the same message again")).clicked()
                            {
                                actions.send = Some(m.clone());
                            }
                            if Some(n) == last_end && changed && quiet(ui, t, Some(icons::ARROW_U_UP_LEFT), tr!("Undo")).on_hover_text(tr!("Take back everything this reply changed")).clicked() {
                                actions.undo = Some(current);
                            }
                        });
                    });
                    // what it used, grouped on a strip of its own under them. What came from the
                    // cache costs about a tenth: apart, so the big number doesn't read as the bill
                    if let Some(used) = tokens {
                        let mut parts = vec![(None, ai::short(used.read.saturating_sub(used.cached)), tr!("new").to_string(), tr!("Tokens the model read anew").to_string())];
                        if used.cached > 0 {
                            parts.push((None, ai::short(used.cached), tr!("cached").into(), tr!("Tokens read again from the cache: about a tenth of the price").into()));
                        }
                        parts.push((None, ai::short(used.written), tr!("written").into(), tr!("Tokens the model wrote").into()));
                        if let Some(d) = used.dollars {
                            parts.push((None, format!("${d:.2}"), String::new(), tr!("What the reply cost, as the provider says").into()));
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| strip(ui, t, &parts, ui.available_width()));
                    }
                }
            }
            heights.1.resize(heights.1.len().max(n + 1), 0.0);
            heights.1[n] = ui.cursor().top() - top;
        }
        // A tool group has its own live header. Keep a single clock between groups.
        if c.run.is_some() && !matches!(c.items.last(), Some(Item::Steps(_))) {
            let elapsed = c.started.map_or(0, |s| s.elapsed().as_secs());
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            paint_state(ui, t, rect.left_center() + vec2(16.0, 0.0), StepState::Running);
            let right = clock_label(ui, t, rect.right_center() - vec2(12.0, 0.0), elapsed);
            shimmer(ui, t, rect.left_center() + vec2(32.0, 0.0), right, tr!("Thinking"));
        }
        if typing {
            ui.ctx().request_repaint();
        }
    }

    /// How to connect each AI, with what Velo finds on this computer: plain text, as a reply
    /// reads, with the commands to copy and the buttons that do the steps.
    fn guide_ui(&mut self, ui: &mut Ui, t: &Theme, actions: &mut Actions) {
        ui.add_space(t.pad);
        ui.horizontal(|ui| {
            kit::caps(ui, t, tr!("CONNECT AN AI"));
            if self.chat.guide {
                kit::right(ui, |ui| {
                    if kit::icon_button(ui, t, icons::X, tr!("Close"), false).clicked() {
                        actions.close_guide = true;
                    }
                });
            }
        });
        prose(ui, t, tr!("Velo answers through an AI that's already on this computer, or one you point it at. Here's what it found."), t.fg_muted, true);
        ui.add_space(t.gap);
        for provider in Provider::ALL {
            let found = self.chat.found.as_ref().and_then(|f| f.first()).map(|(i, m)| (ai::PRESETS[*i].0, m.len()));
            let (status, ready) = match (provider, self.chat.check(provider)) {
                (_, Some(Ok(said))) => (said.clone(), true),
                (Provider::Local, _) if let Some((name, n)) = found => (tr!("{} is running · {} models", name, n), true),
                (_, Some(Err(e))) => (e.clone(), false),
                (Provider::Local, None) => (self.settings.ai.endpoint.clone(), false),
                (p, None) => match p.program().and_then(ai::found) {
                    Some(path) => (path.display().to_string(), true),
                    None => (tr!("not installed").to_string(), false),
                },
            };
            let steps = match provider {
                Provider::ClaudeCode if ready => tr!("Ready. If it says it's signed out: run claude auth login in a terminal. The claude command signs in on its own, apart from the Claude app."),
                Provider::Codex if ready => tr!("Ready. If it asks you to sign in: run codex login in a terminal."),
                Provider::Local if ready => tr!("Answering: pick it and one of its models in the menu under the box."),
                Provider::ClaudeCode => tr!(
                    "1. Install it from claude.com/claude-code.\n2. In the Terminal: claude auth login, and sign in with your Claude account in the browser.\n3. Check with claude auth status: it should say \"loggedIn\": true.\n4. Come back here and send your message again.\nThe claude command keeps its own sign-in: being signed in to the Claude app isn't enough. Velo runs it with nothing but Velo's tools."
                ),
                Provider::Codex => tr!("1. In the Terminal: npm install -g @openai/codex\n2. Then: codex login, and sign in with ChatGPT.\nVelo runs it in a read-only sandbox with Velo's tools."),
                Provider::Local => tr!(
                    "On this computer: install Ollama (ollama.com) or LM Studio and get a model that can use tools (ollama pull qwen2.5:14b; small 7B models often call them wrong). Velo finds them while they run. Free, and nothing leaves this computer.\n\nIn the cloud: pick OpenAI, Anthropic, Gemini, OpenRouter or Groq in the menu under the box, paste its key (kept in the system keychain), then Test the connection."
                ),
            };
            let mut copied = None;
            guide_card(ui, t, provider.name(), &status, Some(ready), |ui| {
                prose(ui, t, steps, t.fg_muted, true);
                if provider != Provider::Local {
                    let command = if provider == Provider::ClaudeCode { "claude auth login" } else { "codex login" };
                    let mut buttons = Vec::new();
                    if TERMINAL {
                        buttons.push((kit::Variant::Outline, Some(icons::TERMINAL_WINDOW), tr!("Open the Terminal")));
                    }
                    buttons.push((kit::Variant::Outline, Some(icons::COPY), tr!("Copy the command")));
                    let shown = kit::actions(ui, t, &buttons);
                    if TERMINAL && shown[0].clicked() {
                        actions.terminal = true;
                    }
                    if shown.last().is_some_and(egui::Response::clicked) {
                        copied = Some(command.to_string());
                    }
                }
            });
            if let Some(text) = copied {
                ui.ctx().copy_text(text);
                self.say(Tone::Done, tr!("Copied"));
            }
        }
        // other apps: the same tools, through the bridge
        let (command, json) = (crate::agent::claude_command(), crate::agent::mcp_json());
        let (mut copied, mut let_in) = (None, false);
        let agents = self.settings.agent.enabled;
        guide_card(ui, t, tr!("Velo in Claude, Cursor"), if agents { tr!("agents let in") } else { tr!("agents kept out") }, Some(agents), |ui| {
            prose(ui, t, tr!("The other way round: those apps drive Velo from outside, while Velo lets agents in (Preferences → AI and agents)."), t.fg_muted, false);
            if !agents {
                let_in = kit::actions(ui, t, &[(kit::Variant::Secondary, Some(icons::ROBOT), tr!("Let agents in"))])[0].clicked();
            }
            // each one's code, and a button under it that copies it
            for (about, text, copy) in [
                (tr!("Claude Code: run this once in a terminal, then start a new session. --scope user adds Velo in every folder; without it, only in the folder you ran it in."), &command, tr!("Copy the command")),
                (tr!("Claude Desktop (Settings → Developer → Edit Config), Cursor and other MCP apps: add this to their MCP servers, then restart them."), &json, tr!("Copy the JSON")),
            ] {
                prose(ui, t, about, t.fg_muted, false);
                Frame::new().fill(t.bg_field).corner_radius(t.radius_sm).inner_margin(t.pad).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(egui::Label::new(RichText::new(text).font(Theme::mono(t.text_xs)).color(t.fg_text)).wrap());
                });
                if kit::actions(ui, t, &[(kit::Variant::Outline, Some(icons::COPY), copy)])[0].clicked() {
                    copied = Some(text);
                }
            }
        });
        if let Some(text) = copied {
            ui.ctx().copy_text(text.clone());
            self.say(Tone::Done, tr!("Copied"));
        }
        if let_in {
            self.settings.agent.enabled = true;
        }
    }

    /// The list of conversations, newest first: a row each (its bin deletes it, with an Undo
    /// on the toast), and a button to hold for deleting them all.
    fn chats_menu(&mut self, ui: &mut Ui, t: &Theme) {
        if ui.button(format!("{}  {}", icons::PLUS, tr!("New chat"))).clicked() {
            self.new_chat();
            ui.close();
        }
        kit::menu_line(ui, t);
        let rows: Vec<(usize, String, String, bool)> =
            self.chat.chats.iter().enumerate().filter(|(_, c)| !c.items.is_empty()).map(|(i, c)| (i, c.title.clone(), format!("{} · {}", c.provider.name(), ago(c.updated)), c.run.is_some())).collect();
        if rows.is_empty() {
            ui.label(RichText::new(tr!("No chats yet")).small().color(t.fg_muted));
        }
        let (mut pick, mut remove) = (None, None);
        let any = !rows.is_empty();
        for (i, title, about, running) in rows {
            let row = kit::row(ui, t, egui::Id::unique(("chat-row", i, &title)), i == self.chat.current);
            let r = row.rect;
            // the bin on the right, over the row
            let bin = Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), vec2(22.0, 22.0));
            let b = (!running).then(|| ui.interact(bin, row.id.with("bin"), Sense::click()).on_hover_text(tr!("Delete")));
            let painter = ui.painter();
            let right = if b.is_some() { bin.left() - 6.0 } else { r.right() - 8.0 };
            let (when, _) = kit::fit_text(painter, pos2(right, r.center().y), Align2::RIGHT_CENTER, ago(self.chat.chats[i].updated), Theme::mono(t.text_xs), t.fg_muted, 90.0);
            kit::fit_text(painter, pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, title, FontId::proportional(t.text_md), t.fg_text, when.left() - r.left() - 18.0);
            if let Some(b) = &b {
                let hot = b.hovered();
                kit::icon_at(
                    painter,
                    bin.center(),
                    icons::TRASH,
                    14.0,
                    if hot {
                        t.error
                    } else if row.hovered() {
                        t.fg_muted
                    } else {
                        t.fg_muted.gamma_multiply(0.5)
                    },
                );
            }
            if b.as_ref().is_some_and(|b| b.clicked()) {
                remove = Some(i);
            } else if row.on_hover_text(&about).clicked() {
                pick = Some(i);
            }
        }
        let mut all = false;
        if any {
            kit::menu_line(ui, t);
            Frame::new().inner_margin(egui::Margin::symmetric(t.pad as i8, (t.gap * 1.5) as i8)).show(ui, |ui| {
                all = kit::hold_button(ui, t, Some(icons::TRASH), tr!("Hold to delete all"), tr!("Deleted"), 1.2);
            });
            if all {
                // the one answering stays
                self.chat.chats.retain(|c| c.run.is_some());
                if self.chat.chats.is_empty() {
                    self.chat.chats.push(Conversation::default());
                }
                self.chat.current = self.chat.chats.len() - 1;
                self.chat.deleted = None;
                self.save_chats();
            }
        }
        if let Some(i) = pick {
            self.chat.current = i;
            self.chat.guide = false;
            self.chat.jump = true;
            ui.close();
        }
        if let Some(i) = remove {
            let gone = self.chat.chats.remove(i);
            if self.chat.chats.is_empty() {
                self.chat.chats.push(Conversation::default());
            }
            if self.chat.current > i || self.chat.current >= self.chat.chats.len() {
                self.chat.current = self.chat.current.saturating_sub(1);
            }
            self.chat.deleted = Some((i, gone));
            self.save_chats();
            self.say_undo(tr!("Chat deleted"), "chat");
        }
    }

    /// The toast's Undo on a deleted chat: it comes back where it was.
    fn chat_undo_delete(&mut self) {
        if !self.toast.as_mut().is_some_and(|toast| toast.acted.take_if(|a| *a == "chat").is_some()) {
            return;
        }
        if let Some((i, chat)) = self.chat.deleted.take() {
            let i = i.min(self.chat.chats.len());
            self.chat.chats.insert(i, chat);
            self.chat.current = i;
            self.save_chats();
        }
    }

    fn apply(&mut self, ctx: &egui::Context, actions: Actions) {
        if let Some(message) = actions.send {
            self.chat_send(ctx, message);
        }
        if let Some(i) = actions.undo {
            self.undo_reply(i);
        }
        if let Some((i, end)) = actions.copy {
            let c = &self.chat.chats[i];
            let from = c.items[..end].iter().rposition(|i| matches!(i, Item::User(_))).map_or(0, |i| i + 1);
            let text: Vec<&str> = c.items[from..end].iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text.as_str()) } else { None }).collect();
            ctx.copy_text(text.join("\n\n"));
            self.say(Tone::Done, tr!("Copied"));
        } else if actions.copied {
            self.say(Tone::Done, tr!("Copied"));
        }
        if actions.close_guide {
            self.chat.guide = false;
        }
        if actions.terminal {
            #[cfg(target_os = "macos")]
            let _ = std::process::Command::new("open").args(["-a", "Terminal"]).spawn();
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                // in a console of its own (CREATE_NEW_CONSOLE)
                let _ = std::process::Command::new("powershell").creation_flags(0x10).spawn();
            }
        }
    }

    /// The prompt bar (AI Elements' Prompt Input): a rounded field that grows with the text, the pictures going with it above, then a button to attach
    /// more, which AI answers, and one round button that sends or stops. Enter sends,
    /// Shift+Enter starts a new line; a picture, or pictures and videos copied as files, pasted
    /// into it are attached.
    fn prompt_bar(&mut self, ui: &mut Ui, t: &Theme) {
        let running = self.busy();
        let id = egui::Id::unique("chat-prompt");
        let focused = ui.ctx().memory(|m| m.has_focus(id));
        let stroke = Stroke::new(1.0, Theme::mix(t.line, t.fg_muted, 0.15));
        let pasted: Vec<std::sync::Arc<egui::ColorImage>> = if focused { ui.input(|i| i.events.iter().filter_map(|e| if let egui::Event::PasteImage(p) = e { Some(p.clone()) } else { None }).collect()) } else { Vec::new() };
        // egui-winit pastes only text or a picture and keeps the key press, so a V let go of with
        // no press seen was a paste: files copied in a file manager are read here
        let mut paste_files = false;
        ui.input(|i| {
            for e in &i.events {
                if let egui::Event::Key { key: Key::V, pressed, .. } = e {
                    paste_files |= focused && !*pressed && !self.chat.v_down;
                    self.chat.v_down = *pressed;
                }
            }
        });
        let ctx = ui.ctx().clone();
        if self.chat.codex_models.is_empty() {
            self.chat.codex_models = ai::codex_models(); // their names, for the button under the box
        }
        let thumbs: Vec<Option<TextureHandle>> = self.chat.pictures.clone().iter().map(|p| self.thumb(&ctx, p)).collect();
        let sees = self.settings.ai.provider.sees_images(&self.settings.ai);
        // how full this conversation's context is, and the account's limits as the provider's
        // CLI last said them (a local model has neither)
        let provider = self.settings.ai.provider;
        let gauge = (provider != Provider::Local).then(|| {
            let limits = self.chat.chats.iter().filter(|c| c.provider == provider && !c.limits.is_empty()).max_by_key(|c| c.updated).map(|c| c.limits.clone()).unwrap_or_default();
            (self.chat.chats[self.chat.current].context, limits)
        });
        let (mut clicked, mut enter, mut attach, mut remove) = (false, false, false, None);
        let wide = ui.available_width() >= 400.0;
        let radius = if wide { t.radius_md + 6 } else { t.radius_md };
        let mut margin = if wide { egui::Margin { top: 14, left: 12, right: 10, bottom: 8 } } else { egui::Margin::same(8) };
        // Include the thumbnail close buttons in the scrollable area.
        if !thumbs.is_empty() {
            margin.top -= 7;
        }
        let frame = Frame::new().fill(t.bg_card).stroke(stroke).corner_radius(radius).inner_margin(margin).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = if wide { 14.0 } else { 8.0 };
            // A caret scroll request can briefly shade the entire line in a short editor.
            ui.spacing_mut().scroll.fade.strength = 0.0;
            // In a short bottom dock even a long draft leaves the title and controls accessible.
            let body_height = self.chat.rect.map_or(200.0, |rect| (rect.height() - t.bar_h - 146.0).clamp(36.0, if thumbs.is_empty() { 200.0 } else { 300.0 }));
            egui::ScrollArea::vertical().id_salt("chat-draft").animated(false).min_scrolled_height(32.0).max_height(body_height).auto_shrink([false, true]).stick_to_bottom(true).show(ui, |ui| {
                if !thumbs.is_empty() {
                    ui.add_space(7.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
                        for (i, tex) in thumbs.iter().enumerate() {
                            let r = picture(ui, t, tex.as_ref(), if wide { 64.0 } else { 52.0 });
                            let x = Rect::from_center_size(r.rect.right_top() + vec2(-3.0, 3.0), vec2(20.0, 20.0));
                            let xr = ui.interact(x, r.id.with("remove"), Sense::click()).on_hover_text(tr!("Remove"));
                            let k = (kit::hover(ui, t, &xr) * 0.5 + if r.hovered() || xr.hovered() { 0.5 } else { 0.25 }).min(1.0);
                            ui.painter().circle(x.center(), 9.5, Theme::mix(t.bg_card, t.bg_control, k), Stroke::new(1.0, t.line));
                            kit::icon_at(ui.painter(), x.center(), icons::X, 12.0, Theme::mix(t.fg_muted, t.fg_text, k));
                            if xr.clicked() {
                                remove = Some(i);
                            }
                        }
                    });
                    if !sees {
                        ui.add(Label::new(small(t, tr!("{} doesn't look at pictures: they won't be sent. Pick a model that does in the menu below.", who(&self.settings.ai, &[]))).color(t.warn)).wrap());
                    }
                }
                let indent = if wide { 5 } else { 2 };
                enter = Frame::new().inner_margin(egui::Margin::symmetric(indent, 0)).show(ui, |ui| self.chat_editor(ui, t, id, wide)).inner;
            });
            let effort = (provider != Provider::Local).then(|| effort_name(&self.settings.ai.effort));
            let effort_w = effort.map_or(0.0, |e| bar_width(ui, t, e, true, false) + 4.0);
            // Give account limits a separate line when they'd squeeze the model picker.
            let mut gauge_w = gauge.as_ref().map_or(0.0, |(context, limits)| gauge_width(ui, t, *context, limits));
            let show_scene = !self.session.project.scenes.is_empty();
            let min_controls = if show_scene { 270.0 } else { 194.0 };
            if gauge_w > 0.0 && ui.available_width() < min_controls + effort_w + gauge_w {
                if let Some((context, limits)) = &gauge {
                    ui.horizontal(|ui| usage_gauge(ui, t, *context, limits));
                }
                gauge_w = 0.0;
            }
            // Centre the smaller attachment and model controls on the send button.
            ui.spacing_mut().interact_size.y = 28.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = if wide { 4.0 } else { 2.0 };
                attach = prompt_action(ui, t, icons::PLUS, tr!("Attach pictures (or drop or paste them)")).clicked();
                if show_scene {
                    let room = ui.available_width() - 166.0 - effort_w - gauge_w;
                    self.chat_scene_picker(ui, t, id, room);
                }
                kit::right(ui, |ui| {
                    // one round button: an arrow to send, a square to stop
                    let (rect, b) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                    let ready = running || !self.chat.draft.trim().is_empty();
                    let active = ui.ctx().animate_bool_with_time(id.with("ready"), ready, t.motion);
                    let fill = Theme::mix(t.bg_control, t.accent, active);
                    let ink = if ready { crate::theme::on_color(t.accent) } else { t.fg_muted };
                    let k = kit::hover(ui, t, &b);
                    let c = rect.center();
                    ui.painter().circle_filled(c, 14.0 + active * k, fill.gamma_multiply(1.0 - 0.12 * k));
                    if running {
                        ui.painter().rect_filled(Rect::from_center_size(c, vec2(9.0, 9.0)), 2, ink);
                    } else {
                        arrow(ui.painter(), c, ink, false);
                    }
                    clicked = ready && b.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if running { tr!("Stop") } else { tr!("Send (Enter)") }).clicked();
                    if let Some((context, limits)) = gauge.as_ref().filter(|_| gauge_w > 0.0) {
                        ui.add_space(6.0);
                        usage_gauge(ui, t, *context, limits);
                        ui.add_space(6.0);
                    }
                    if let Some(effort) = effort {
                        self.effort_menu(ui, t, effort);
                    }
                    self.provider_menu(ui, t);
                });
            });
        });
        self.chat.composer = Some(frame.response.rect);
        if let Some(i) = remove {
            self.chat.pictures.remove(i);
        }
        for p in pasted {
            let rgba: Vec<u8> = p.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
            let picture = image::RgbaImage::from_raw(p.size[0] as u32, p.size[1] as u32, rgba).map(image::DynamicImage::ImageRgba8).ok_or_else(|| tr!("not a picture").to_string());
            self.chat_attach(picture, tr!("the pasted picture"));
        }
        // no files on the clipboard (text, a picture): nothing more to do
        if paste_files && let Ok(files) = arboard::Clipboard::new().and_then(|mut c| c.get().file_list()) {
            let files: Vec<PathBuf> = files.into_iter().filter(|p| is_picture(p) || is_video(p)).collect();
            self.chat_attach_files(&files);
        }
        if attach && let Some(files) = rfd::FileDialog::new().add_filter(tr!("Pictures"), &PICTURES).add_filter(tr!("Videos"), &velo_engine::media::MOVIES).pick_files() {
            self.chat_attach_files(&files);
        }
        if running && clicked {
            if let Some(c) = self.chat.chats.iter_mut().find(|c| c.run.is_some()) {
                c.run = None;
                c.items.push(Item::Note(tr!("Stopped").into()));
                c.items.push(Item::End { seconds: c.started.take().map_or(0, |s| s.elapsed().as_secs() as u32), steps: 0, tokens: c.tokens.take() });
            }
            self.session.close_merge();
            self.save_chats();
        } else if !running && (clicked || enter) && !self.chat.draft.trim().is_empty() {
            self.send_draft(ui.ctx());
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
    }

    /// Which AI answers and with which model, in the space left by the other controls.
    fn provider_menu(&mut self, ui: &mut Ui, t: &Theme) {
        let ready = match self.chat.check(self.settings.ai.provider) {
            Some(Ok(_)) => Theme::TONE_DONE,
            Some(Err(_)) => t.error,
            None => t.fg_muted,
        };
        let room = ui.available_width();
        // the model when one is picked, else who answers with its own
        let provider = self.settings.ai.provider;
        let shown = match provider.model(&mut self.settings.ai).trim() {
            "" => who(&self.settings.ai, &[]),
            model => ai::model_name(model, &self.chat.codex_models).to_string(),
        };
        let r = bar_button(ui, t, None, Some(ready), &shown, true, room).on_hover_text(who(&self.settings.ai, &self.chat.codex_models));
        // VELO_DEMO_AI_MENU=1|models: this menu open from the start, its models too (screenshots)
        static DEMO: std::sync::Once = std::sync::Once::new();
        let mut demo = false;
        if std::env::var_os("VELO_DEMO_AI_MENU").is_some() {
            DEMO.call_once(|| demo = true);
        }
        if demo {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&r));
        }
        if r.clicked() || demo {
            // fresh each time it opens: the tests, the models, the local servers
            self.chat.has_key = Some(ai::key(&self.settings.ai.endpoint).is_some());
            self.chat.codex_models = ai::codex_models();
            self.chat.filter.clear();
            for p in Provider::ALL {
                self.chat_check(ui.ctx(), p);
            }
            self.chat_work(ui.ctx(), || News::Found(ai::detect()));
        }
        let bar = self.chat.composer.unwrap_or(r.rect);
        composer_menu(&r, t, bar, |ui| {
            let room = (bar.top() - ui.ctx().content_rect().top() - 42.0).max(96.0);
            egui::ScrollArea::vertical().id_salt("provider").max_height(room).auto_shrink([false, true]).show(ui, |ui| self.provider_menu_ui(ui, t));
        });
    }

    /// How long the model thinks: a button under the box, and over it a slider from faster to
    /// smarter with a stop per effort, as Claude's apps have it.
    fn effort_menu(&mut self, ui: &mut Ui, t: &Theme, name: &str) {
        // Preserve room for the model when the toolbar is narrow.
        let label = if ui.available_width() < bar_width(ui, t, name, true, false) + 82.0 { "" } else { name };
        let r = bar_button(ui, t, Some(icons::SPARKLE), None, label, false, f32::INFINITY).on_hover_text(format!("{name} · {}", tr!("Effort: how long the model thinks before it acts")));
        let at = ai::EFFORTS.iter().position(|e| *e == self.settings.ai.effort).unwrap_or(2);
        let mut picked = None;
        // over the box, from its left edge, as it sits at the bottom of the panel
        composer_menu(&r, t, self.chat.composer.unwrap_or(r.rect), |ui| {
            Frame::new().inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr!("Effort")).color(t.fg_muted));
                    ui.label(RichText::new(name).color(t.fg_text).strong());
                    kit::right(ui, |ui| {
                        let (rect, i) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                        kit::icon_at(ui.painter(), rect.center(), icons::INFO, 14.0, t.fg_muted);
                        i.on_hover_text(tr!("Faster replies, or smarter ones that take longer. Claude Code and Codex both take it; a local model doesn't."));
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(small(t, tr!("Faster")).color(t.fg_muted));
                    kit::right(ui, |ui| ui.label(small(t, tr!("Smarter")).color(t.fg_muted)));
                });
                picked = stops(ui, t, ai::EFFORTS.len(), at);
            });
        });
        if let Some(i) = picked {
            self.settings.ai.effort = ai::EFFORTS[i].into();
        }
    }

    fn provider_menu_ui(&mut self, ui: &mut Ui, t: &Theme) {
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing.y = 5.0;
        kit::caps(ui, t, tr!("WHO ANSWERS"));
        for provider in Provider::ALL {
            let (note, dot) = match self.chat.check(provider) {
                Some(Ok(_)) => (tr!("ready"), Some(Theme::TONE_DONE)),
                Some(Err(_)) => (tr!("not set up"), Some(t.error)),
                None => (tr!("trying…"), None),
            };
            let chosen = self.settings.ai.provider == provider;
            if menu_choice(ui, t, chosen, provider.name(), note, dot).clicked() && !chosen {
                self.settings.ai.provider = provider;
                self.chat.filter.clear();
                self.chat_check(&ctx, provider);
            }
        }
        let provider = self.settings.ai.provider;
        ui.add_space(t.gap);
        kit::menu_line(ui, t);
        ui.add_space(t.gap);
        kit::caps(ui, t, tr!("MODEL"));
        // the models to pick from (id, name): Claude's aliases, Codex's list, what the endpoint offers
        let (models, default): (Vec<(String, String)>, Option<&str>) = match provider {
            Provider::ClaudeCode => (ai::CLAUDE_MODELS.iter().map(|(id, name)| (id.to_string(), name.to_string())).collect(), Some(tr!("Claude Code's default"))),
            Provider::Codex => (self.chat.codex_models.clone(), Some(tr!("Codex's default"))),
            Provider::Local => (self.chat.models.as_ref().and_then(|m| m.as_ref().ok()).into_iter().flatten().map(|m| (m.clone(), m.clone())).collect(), None),
        };
        if let (Provider::Local, None) = (provider, &self.chat.models) {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(12.0));
                ui.label(RichText::new(tr!("Asking for its models…")).small().color(t.fg_muted));
            });
        }
        // the models in a menu of their own beside this one, a search on top when the list is long
        let current = provider.model(&mut self.settings.ai).trim().to_string();
        let shown = if current.is_empty() { default.unwrap_or(tr!("None")).to_string() } else { ai::model_name(&current, &self.chat.codex_models).to_string() };
        let row = menu_more(ui, t, &shown);
        if std::env::var("VELO_DEMO_AI_MENU").as_deref() == Ok("models") {
            let models = egui::containers::menu::SubMenu::id_from_widget_id(row.id);
            egui::containers::menu::MenuState::mark_shown(ui.ctx(), models);
            egui::containers::menu::MenuState::from_ui(ui, |state, _| state.open_item = Some(models));
        }
        let config = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let mut picked = None;
        egui::containers::menu::SubMenu::new().config(config).show(ui, &row, |ui| {
            ui.set_width(260.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            if models.len() > 12 {
                ui.add(kit::field(&mut self.chat.filter).hint_text(format!("{}  {}", icons::MAGNIFYING_GLASS, tr!("Search…"))).desired_width(ui.available_width()));
                ui.add_space(t.gap);
            }
            let words = self.chat.filter.to_lowercase();
            egui::ScrollArea::vertical().id_salt("ai-models").max_height(320.0).show(ui, |ui| {
                if let Some(default) = default
                    && menu_choice(ui, t, current.is_empty(), default, "", None).clicked()
                {
                    picked = Some(String::new());
                }
                for (id, name) in models.iter().filter(|(id, name)| id.to_lowercase().contains(&words) || name.to_lowercase().contains(&words)) {
                    if menu_choice(ui, t, *id == current, name, "", None).clicked() {
                        picked = Some(id.clone());
                    }
                }
            });
            if picked.is_some() {
                ui.close();
            }
        });
        if let Some(m) = picked {
            if provider == Provider::Local {
                self.settings.ai.sees_images = ai::sees(&m);
            }
            *provider.model(&mut self.settings.ai) = m;
        }
        if provider == Provider::Local {
            ui.checkbox(&mut self.settings.ai.sees_images, tr!("The model can look at pictures"));
            self.connect_ui(ui, t, &ctx);
        }
        ui.add_space(t.gap);
        kit::menu_line(ui, t);
        ui.add_space(t.gap);
        // the test, and what it found
        ui.horizontal(|ui| {
            let trying = self.chat.checking.contains(&provider);
            if ui.add_enabled(!trying, egui::Button::new(tr!("Test the connection"))).clicked() {
                self.chat_check(&ctx, provider);
            }
            if trying {
                ui.add(egui::Spinner::new().size(12.0));
            }
        });
        match self.chat.check(provider) {
            Some(Ok(said)) => ui.add(Label::new(small(t, format!("{}  {said}", icons::CHECK)).color(Theme::TONE_DONE)).wrap()),
            Some(Err(e)) => ui.add(Label::new(small(t, format!("{}  {e}", icons::WARNING)).color(t.error)).wrap().selectable(true)),
            None => ui.label(""),
        };
        if ui.button(format!("{}  {}", icons::INFO, tr!("How to connect an AI…"))).clicked() {
            self.chat.guide = true;
            ui.close();
        }
    }

    /// For a model behind an API: the services to connect in a click (the local ones found
    /// running marked), the endpoint, its key.
    fn connect_ui(&mut self, ui: &mut Ui, t: &Theme, ctx: &egui::Context) {
        ui.add_space(t.gap);
        kit::menu_line(ui, t);
        ui.add_space(t.gap);
        kit::caps(ui, t, tr!("CONNECT"));
        let current = ai::preset(&self.settings.ai.endpoint);
        let mut pick = None;
        let shown = current.map_or_else(|| self.settings.ai.endpoint.clone(), |i| ai::PRESETS[i].0.to_string());
        egui::ComboBox::from_id_salt("service").width(ui.available_width()).selected_text(shown).truncate().show_ui(ui, |ui| {
            for (i, (name, endpoint, _)) in ai::PRESETS.iter().enumerate() {
                let running = self.chat.found.as_ref().is_some_and(|f| f.iter().any(|(j, _)| *j == i));
                let label = if running { format!("● {name}") } else { name.to_string() };
                if kit::menu_tick(ui, t, current == Some(i), &label).on_hover_text(if running { tr!("Running on this computer") } else { endpoint }).clicked() {
                    pick = Some(i);
                    ui.close();
                }
            }
        });
        let mut changed = false;
        if let Some(i) = pick.filter(|i| Some(*i) != current) {
            self.settings.ai.endpoint = ai::PRESETS[i].1.into();
            self.settings.ai.model.clear();
            changed = true;
        }
        ui.label(RichText::new(tr!("Endpoint (OpenAI-compatible)")).small().color(t.fg_muted));
        let r = ui.add(kit::field(&mut self.settings.ai.endpoint).desired_width(f32::INFINITY).font(Theme::mono(t.text_sm)));
        changed |= r.lost_focus();
        if changed {
            self.chat.has_key = Some(ai::key(&self.settings.ai.endpoint).is_some());
            self.chat.checks.retain(|c| c.0 != Provider::Local);
            self.chat_check(ctx, Provider::Local);
        }
        // a cloud service's key, kept by the system keychain
        let preset = ai::preset(&self.settings.ai.endpoint);
        if preset.is_some_and(|i| ai::PRESETS[i].2.is_none()) {
            ui.label(RichText::new(tr!("No key needed: it runs on this computer.")).small().color(t.fg_muted));
            // a context too small is cut without a word: the model forgets the tools
            let wanted = ai::context_wanted() / 1024;
            let how = if preset == Some(0) {
                tr!("Give the model {}K of context or more (OLLAMA_CONTEXT_LENGTH={}): Velo's instructions and tools alone take about {}K, and a smaller one is cut without a word.", wanted, wanted * 1024, ai::context_floor().div_ceil(1024))
            } else {
                tr!("Load the model with {}K of context or more: Velo's instructions and tools alone take about {}K, and a smaller one is cut without a word.", wanted, ai::context_floor().div_ceil(1024))
            };
            ui.add(Label::new(small(t, how).color(t.fg_muted)).wrap());
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("API key")).small().color(t.fg_muted));
            if let Some(url) = preset.and_then(|i| ai::PRESETS[i].2) {
                kit::right(ui, |ui| ui.hyperlink_to(RichText::new(format!("{}  {}", tr!("Get a key"), icons::ARROW_SQUARE_OUT)).small(), url));
            }
        });
        ui.horizontal(|ui| {
            let saved = self.chat.has_key == Some(true);
            let hint = if saved { tr!("Saved in the keychain") } else { tr!("No key") };
            let room = ui.available_width() - if saved { 150.0 } else { 70.0 };
            ui.add_sized(vec2(room, t.control_h), kit::field(&mut self.chat.key).password(true).hint_text(hint));
            if kit::button(ui, t, None, tr!("Save"), false).clicked() {
                let key = std::mem::take(&mut self.chat.key);
                match ai::set_key(&self.settings.ai.endpoint, &key) {
                    Ok(()) => {
                        self.chat.has_key = Some(!key.trim().is_empty());
                        self.chat_check(ctx, Provider::Local);
                    }
                    Err(e) => self.say(Tone::Error, tr!("The keychain said no: {}", e)),
                }
            }
            if saved && kit::button(ui, t, None, tr!("Remove"), false).clicked() && ai::set_key(&self.settings.ai.endpoint, "").is_ok() {
                self.chat.has_key = Some(false);
            }
        });
    }
}

/// What the conversation asked for while drawing (applied after it).
#[derive(Default)]
struct Actions {
    send: Option<Message>,
    undo: Option<usize>,
    copy: Option<(usize, usize)>,
    /// Something was copied: the toast says so.
    copied: bool,
    close_guide: bool,
    terminal: bool,
}

/// Where "Open the Terminal" opens one: Terminal on macOS, PowerShell on Windows.
const TERMINAL: bool = cfg!(any(target_os = "macos", windows));

/// Keep the text left-aligned inside a right-aligned bubble sized to its contents.
fn user_bubble(ui: &mut Ui, t: &Theme, message: &Message) -> Rect {
    let mentions = message.scenes.as_ref().map_or(&[][..], |s| s.mentions.as_slice());
    let size = t.text_md + 1.0;
    let format = TextFormat { font_id: FontId::proportional(size), color: t.fg_text, line_height: Some((size * 1.55).round()), ..Default::default() };
    let mut job = scenes::highlighted(&message.text, mentions, format, t);
    let margin = egui::Margin::symmetric(14, 8);
    job.wrap.max_width = (ui.available_width() * 0.85 - margin.sum().x).max(1.0);
    let text = ui.painter().layout_job(job);
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        let bubble = Frame::new().fill(t.bg_control).corner_radius(CornerRadius::same(t.radius_md + 6)).inner_margin(margin);
        let result = bubble.show(ui, |ui| ui.add(Label::new(text.clone()).selectable(true)));
        scenes::mention_icons(ui, t, &text, result.inner.rect.min, mentions, None);
        result.response.rect
    })
    .inner
}

/// Readable plain text (AI Elements' Response): 14 px on a 22-px line, paragraphs apart.
fn prose(ui: &mut Ui, t: &Theme, text: &str, color: Color32, selectable: bool) {
    let size = t.text_md + 1.0;
    for (i, paragraph) in text.split("\n\n").enumerate() {
        if i > 0 {
            ui.add_space(4.0);
        }
        let format = TextFormat { font_id: FontId::proportional(size), color, line_height: Some((size * 1.6).round()), ..Default::default() };
        let mut job = LayoutJob::single_section(paragraph.trim_end().to_string(), format);
        job.wrap.max_width = ui.available_width();
        ui.add(egui::Label::new(job).wrap().selectable(selectable));
    }
}

/// A suggestion (AI Elements' Suggestion): a row as wide as the panel, a spark before its words.
fn suggestion(ui: &mut Ui, t: &Theme, text: &str) -> egui::Response {
    let width = ui.available_width();
    let format = TextFormat { font_id: FontId::proportional(t.text_md), color: t.fg_text, line_height: Some((t.text_md * 1.45).round()), ..Default::default() };
    let mut job = LayoutJob::single_section(text.to_string(), format);
    job.wrap.max_width = width - 52.0;
    let galley = ui.painter().layout_job(job);
    let (rect, r) = ui.allocate_exact_size(vec2(width, galley.size().y + 18.0), Sense::click());
    let k = kit::hover(ui, t, &r);
    ui.painter().rect_filled(rect, t.radius_md, Theme::mix(t.bg_panel, t.fg_text, 0.025 + 0.045 * k));
    ui.painter().rect_stroke(rect, t.radius_md, Stroke::new(1.0, t.line), StrokeKind::Inside);
    kit::icon_at(ui.painter(), pos2(rect.left() + 17.0, rect.center().y), icons::SPARKLE, 14.0, Theme::mix(t.fg_muted, t.accent, k));
    ui.painter().galley(pos2(rect.left() + 34.0, rect.center().y - galley.size().y / 2.0), galley, t.fg_text);
    kit::icon_at(ui.painter(), pos2(rect.right() - 16.0, rect.center().y), icons::ARROW_RIGHT, 13.0, t.fg_muted.gamma_multiply(k));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A picture as a rounded square, cropped to fill it; bigger while hovered.
fn picture(ui: &mut Ui, t: &Theme, tex: Option<&TextureHandle>, size: f32) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let round = CornerRadius::same(t.radius_md);
    match tex {
        Some(tex) => {
            let [w, h] = tex.size().map(|v| v as f32);
            let (u, v) = if w > h { ((1.0 - h / w) / 2.0, 0.0) } else { (0.0, (1.0 - w / h) / 2.0) };
            egui::Image::new((tex.id(), rect.size())).uv(Rect::from_min_max(pos2(u, v), pos2(1.0 - u, 1.0 - v))).corner_radius(round).paint_at(ui, rect);
        }
        None => {
            ui.painter().rect_filled(rect, round, t.bg_control);
            kit::icon_at(ui.painter(), rect.center(), icons::IMAGE, 18.0, t.fg_muted);
        }
    }
    ui.painter().rect_stroke(rect, round, Stroke::new(1.0, t.line), StrokeKind::Inside);
    match tex {
        Some(tex) => r.on_hover_ui(|ui| {
            let [w, h] = tex.size().map(|v| v as f32);
            let k = 260.0 / w.max(h);
            ui.image((tex.id(), vec2(w * k, h * k)));
        }),
        None => r.on_hover_text(tr!("This picture is gone")),
    }
}

/// An effort as the box names it. Its words have lines of their own in the catalog ("effort:
/// High"): the audio's High is another word in Italian.
fn effort_name(effort: &str) -> &'static str {
    let (line, english) = match effort {
        "low" => ("effort: Low", "Low"),
        "medium" => ("effort: Medium", "Medium"),
        "xhigh" => ("effort: Extra high", "Extra high"),
        "max" => ("effort: Max", "Max"),
        _ => ("effort: High", "High"),
    };
    crate::i18n::lookup(line).unwrap_or(english)
}

/// How wide a [`bar_button`] with this text is: an icon or a dot before it, a caret after.
fn composer_menu(r: &egui::Response, t: &Theme, bar: Rect, body: impl FnOnce(&mut Ui)) {
    let frame = Frame::popup(&r.ctx.global_style()).inner_margin(10).corner_radius(t.radius_md);
    let width = (bar.width() - frame.total_margin().sum().x).max(1.0);
    egui::Popup::menu(r).anchor(bar).align(egui::RectAlign::TOP_START).align_alternatives(&[]).gap(8.0).width(bar.width()).frame(frame).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(width);
        ui.with_layout(Layout::top_down(Align::Min), body);
    });
}

fn bar_width(ui: &Ui, t: &Theme, text: &str, icon: bool, caret: bool) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), t.small(), t.fg_text).size().x + if icon { 23.0 } else { 16.0 } + if caret { 20.0 } else { 7.0 }
}

/// Keep the attach and mention glyphs on the same baseline as the scene thumbnail.
fn prompt_action(ui: &mut Ui, t: &Theme, glyph: &str, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    let hover = kit::hover(ui, t, &r);
    ui.painter().rect_filled(rect, t.radius_sm, t.bg_control.gamma_multiply(hover));
    kit::icon_at(ui.painter(), rect.center(), glyph, 16.0, Theme::mix(t.fg_muted, t.fg_text, 0.65 + hover * 0.35));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

/// A button of the row under the box (who answers, the effort): an icon, or a dot when Velo
/// knows whether that AI is ready, its text, a caret when it opens a list; lit while hovered or
/// open, sunk while pressed, as the app's buttons are. At most `room` wide.
fn bar_button(ui: &mut Ui, t: &Theme, icon: Option<&str>, dot: Option<Color32>, text: &str, caret: bool, room: f32) -> egui::Response {
    let (lead, tail) = (if icon.is_some() { 23.0 } else { 16.0 }, if caret { 20.0 } else { 7.0 });
    let (rect, r) = ui.allocate_exact_size(vec2(bar_width(ui, t, text, icon.is_some(), caret).min(room.max(54.0)), 24.0), Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r));
    let k = kit::hover(ui, t, &r).max(if open { 1.0 } else { 0.0 });
    let shape = if r.is_pointer_button_down_on() { rect.shrink(1.0) } else { rect };
    let painter = ui.painter();
    painter.rect_filled(shape, t.radius_sm, t.bg_control.gamma_multiply(k));
    if !t.disable_effects && icon.is_some() && text == effort_name("max") {
        let phase = if t.motion > 0.0 { (seconds() * 0.38).fract() as f32 } else { 0.5 };
        painter.rect_filled(shape, t.radius_sm, t.accent.gamma_multiply(0.10));
        if t.motion > 0.0 {
            let x = shape.left() - 12.0 + phase * (shape.width() + 24.0);
            for w in [24.0, 16.0, 8.0] {
                painter.with_clip_rect(Rect::from_center_size(pos2(x, shape.center().y), vec2(w, shape.height()))).rect_filled(shape, t.radius_sm, t.accent.gamma_multiply(0.085));
            }
            kit::animate(ui.ctx());
        }
    }
    let (y, ink) = (shape.center().y, Theme::mix(t.fg_muted, t.fg_text, 0.75 + 0.25 * k));
    if let Some(icon) = icon {
        kit::icon_at(painter, pos2(shape.left() + 12.0, y), icon, 13.0, ink);
    } else if let Some(dot) = dot {
        painter.circle_filled(pos2(shape.left() + 8.0, y), 2.5, dot);
    }
    kit::fit_text(painter, pos2(shape.left() + lead, y), Align2::LEFT_CENTER, text, t.small(), ink, shape.width() - lead - tail);
    if caret {
        let turn = ui.ctx().animate_bool_with_time(r.id.with("turn"), open, t.motion);
        kit::icon_turned(painter, pos2(shape.right() - 11.0, y), icons::CARET_DOWN, 11.0, ink, std::f32::consts::PI * turn);
    }
    kit::focus_ring(ui, t, &r, t.radius_sm);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A slider that stops at `n` places: a track with a dot at each, a handle on the one at `at`.
/// Clicked or dragged, the nearest place, when it's another one.
fn stops(ui: &mut Ui, t: &Theme, n: usize, at: usize) -> Option<usize> {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click_and_drag());
    let inner = rect.shrink2(vec2(14.0, 0.0)); // the end places sit inside the track's ends
    let x = |i: usize| inner.left() + inner.width() * i as f32 / (n - 1) as f32;
    let (painter, y) = (ui.painter(), rect.center().y);
    painter.rect_filled(rect, 14.0, t.bg_control);
    let selected = inner.left() + ui.ctx().animate_value_with_time(r.id.with("effort"), x(at) - inner.left(), t.motion);
    for i in (0..n).filter(|i| *i != at) {
        painter.circle_filled(pos2(x(i), y), 2.0, t.fg_muted);
    }
    let k = kit::hover(ui, t, &r);
    painter.circle(pos2(selected, y), 6.0 + k, t.fg_text, Stroke::new(2.0, t.accent));
    let to = r.interact_pointer_pos().filter(|_| r.clicked() || r.dragged()).map(|p| ((p.x - inner.left()) / inner.width() * (n - 1) as f32).round().clamp(0.0, (n - 1) as f32) as usize);
    r.on_hover_cursor(egui::CursorIcon::PointingHand);
    to.filter(|i| *i != at)
}

/// A line of the AI's menu that opens a menu of its own beside it: what's chosen, an arrow.
fn menu_more(ui: &mut Ui, t: &Theme, text: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let k = kit::hover(ui, t, &r);
    let painter = ui.painter();
    painter.rect_filled(rect, t.radius_sm, Theme::mix(t.bg_field, t.fg_text, 0.03 + 0.04 * k));
    let y = rect.center().y;
    kit::icon_at(painter, pos2(rect.left() + 14.0, y), icons::ROBOT, 14.0, t.fg_muted);
    kit::fit_text(painter, pos2(rect.left() + 28.0, y), Align2::LEFT_CENTER, text, t.body(), t.fg_text, rect.width() - 54.0);
    kit::icon_at(painter, pos2(rect.right() - 12.0, y), icons::CARET_RIGHT, 12.0, Theme::mix(t.fg_muted, t.fg_text, k));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A line of the AI's menu: a tick when chosen, its name, a note on the right with a dot before
/// it when it has a color.
fn menu_choice(ui: &mut Ui, t: &Theme, chosen: bool, name: &str, note: &str, dot: Option<Color32>) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let k = kit::hover(ui, t, &r);
    let painter = ui.painter();
    if chosen || k > 0.0 {
        let fill = if chosen { Theme::mix(t.bg_card, t.select, 0.16) } else { Theme::mix(t.bg_card, t.fg_text, 0.06 * k) };
        painter.rect_filled(rect, t.radius_sm, fill);
    }
    let y = rect.center().y;
    if chosen {
        kit::icon_at(painter, pos2(rect.left() + 12.0, y), icons::CHECK, 13.0, t.accent);
    }
    let (said, _) = kit::fit_text(painter, pos2(rect.right() - 8.0, y), Align2::RIGHT_CENTER, note, Theme::mono(t.text_xs), t.fg_muted, rect.width() * 0.45);
    let mut right = said.left();
    if let Some(dot) = dot {
        painter.circle_filled(pos2(said.left() - 8.0, y), 3.0, dot);
        right -= 14.0;
    }
    kit::fit_text(painter, pos2(rect.left() + 26.0, y), Align2::LEFT_CENTER, name, t.body(), t.fg_text, right - rect.left() - 34.0);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A value from a command's settings, short: a number with two decimals at most, a list of
/// them, a word.
fn short_value(v: &Value) -> String {
    match v {
        Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), |f| format!("{}", (f * 100.0).round() / 100.0)),
        Value::String(s) => s.chars().take(40).collect(),
        Value::Array(a) => a.iter().map(short_value).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// A command as people say it, from its label (`ai::label`): what was done (the operator's or
/// the tool's name) and to what (nodes by their names in `project`).
fn describe(label: &str, project: &Project) -> (String, String) {
    let (head, rest) = label.split_once(' ').unwrap_or((label, ""));
    let name = |id: &str| project.graphs().flat_map(|s| &s.nodes).find(|n| n.id == id).map_or_else(|| id.to_string(), |n| n.name.clone());
    let kind = |id: &str| velo_core::node_kind(id).map(|k| crate::i18n::t(k.label).to_string());
    if head.contains('.') {
        let title = velo_core::find(head).map_or_else(|| head.to_string(), |o| crate::i18n::t(o.label).to_string());
        let p: Value = serde_json::from_str(rest).unwrap_or_default();
        let end = |k: &str| p[k][0].as_str().map(name);
        let some = |parts: Vec<Option<String>>| parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let detail = match head {
            "edge.connect" => match (end("from"), end("to")) {
                (Some(a), Some(b)) => format!("{a} → {b}"),
                (a, b) => a.or(b).unwrap_or_default(),
            },
            "node.add" => match (p["name"].as_str(), p["kind"].as_str().and_then(kind)) {
                (Some(n), Some(k)) if n != k => format!("{n} · {k}"),
                (Some(n), _) => n.into(),
                (None, k) => k.unwrap_or_default(),
            },
            "node.set_param" => some(vec![p["node"].as_str().map(name), p["param"].as_str().map(|q| format!("{q} = {}", short_value(&p["value"])))]),
            "mapping.add" | "mapping.set" => some(vec![p["node"].as_str().map(name), p["param"].as_str().map(String::from), p["source"].as_str().map(|s| format!("← {s}"))]),
            _ => some(["name", "node", "scene", "param", "source"].iter().map(|k| p[*k].as_str().map(|v| if *k == "node" { name(v) } else { v.to_string() })).collect()),
        };
        return (title, detail);
    }
    // a shell command (Codex's own), or a tool: its name, and after a · what it was asked about
    if let Some(command) = label.strip_prefix("shell ") {
        return (tr!("Ran a command").into(), command.into());
    }
    let (tool, about) = label.split_once(" · ").unwrap_or((label, ""));
    let title = match tool {
        "query project" => tr!("Read the project"),
        "list nodes" => tr!("Read the node catalog"),
        "describe node" => tr!("Read a node's guide"),
        "search operators" => tr!("Looked up commands"),
        "use recipe" => tr!("Used a recipe"),
        "snapshot" => tr!("Looked at the preview"),
        "listen" => tr!("Listened to the music"),
        "generate image" => tr!("Asked for pictures"),
        "generation status" => tr!("Checked on the pictures"),
        "undo" => tr!("Took back a step"),
        "checkpoint" => tr!("Marked a step"),
        "video frames" => tr!("Looked at a video"),
        other => {
            let mut c = other.chars();
            return (c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect()), about.into());
        }
    };
    (title.into(), kind(about).unwrap_or_else(|| about.into()))
}

/// How long until `unix` (seconds), short: "2 h 10 min", "25 min".
fn until(unix: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let m = unix.saturating_sub(now).div_ceil(60);
    match (m / 60 / 24, m / 60, m % 60) {
        (d, _, _) if d > 0 => tr!("{} d {} h", d, m / 60 % 24),
        (_, 0, m) => tr!("{} min", m),
        (_, h, m) => tr!("{} h {} min", h, m),
    }
}

/// What the gauge says beside its ring: the tokens left (or so far, with no window known).
fn gauge_left(context: Context) -> Option<String> {
    match (context.used, context.window) {
        (Some(u), Some(w)) => Some(ai::short(w.saturating_sub(u))),
        (Some(u), None) => Some(ai::short(u)),
        _ => None,
    }
}

/// The limit the gauge shows on a chip: the nearest to running out once past half, and how far.
fn gauge_limit(limits: &[ai::Limit]) -> Option<(String, f32)> {
    let l = limits.iter().filter(|l| l.hit || l.used.is_some_and(|k| k >= 0.5)).max_by(|a, b| a.used.unwrap_or(1.0).total_cmp(&b.used.unwrap_or(1.0)))?;
    let k = if l.hit { 1.0 } else { l.used.unwrap_or(0.0) };
    Some((format!("{} {}%", if l.window == "five_hour" || l.window == "300" { "5h" } else { "7d" }, (k * 100.0).round()), k))
}

/// How wide the gauge is, with the room round it: what the row leaves the buttons before it.
fn gauge_width(ui: &Ui, t: &Theme, context: Context, limits: &[ai::Limit]) -> f32 {
    if context.used.is_none() && limits.is_empty() {
        return 0.0;
    }
    let text = |s: String| ui.painter().layout_no_wrap(s, Theme::mono(t.text_xs - 1.0), t.fg_muted).size().x;
    let ring = if context.window.is_some() && context.used.is_some() { 13.0 + 5.0 } else { 0.0 };
    let left = gauge_left(context).map_or(0.0, |s| text(s) + 5.0 + 9.0 + 5.0);
    let limit = gauge_limit(limits).map_or(0.0, |(s, _)| text(s) + 10.0 + 5.0);
    ring + left + limit + 12.0
}

/// How full the model's context is, as a ring with what's left beside it, and the account's
/// usage limit nearest to running out (on a chip, once past half); everything on hover. Drawn
/// right to left, beside the send button.
fn usage_gauge(ui: &mut Ui, t: &Theme, context: Context, limits: &[ai::Limit]) {
    let share = context.used.zip(context.window).map(|(u, w)| (u as f32 / w.max(1) as f32).clamp(0.0, 1.0));
    if context.used.is_none() && limits.is_empty() {
        return;
    }
    let tone = |k: f32| {
        if k >= 0.95 {
            t.error
        } else if k >= 0.8 {
            t.warn
        } else {
            t.accent
        }
    };
    let mut said = Vec::new();
    match (context.used, context.window) {
        (Some(u), Some(w)) => said.push(tr!("Context: {} of {} tokens, {} left", ai::short(u), ai::short(w), ai::short(w.saturating_sub(u)))),
        (Some(u), None) => said.push(tr!("Context: {} tokens so far", ai::short(u))),
        _ => {}
    }
    for l in limits {
        let mut line = match (l.hit, l.used) {
            (true, _) => tr!("{}: reached", l.name()),
            (false, Some(k)) => tr!("{}: {}% used", l.name(), (k * 100.0).round()),
            (false, None) => tr!("{}: fine", l.name()),
        };
        if let Some(at) = l.resets {
            line = tr!("{} · starts again in {}", line, until(at));
        }
        said.push(line);
    }
    let r = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            // (right to left: the ring nearest the button, what's left before it, the limit first)
            if let Some(k) = share {
                let (rect, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
                let c = rect.center();
                ui.painter().circle_stroke(c, 5.0, Stroke::new(1.5, Theme::mix(t.line, t.fg_text, 0.15)));
                if k > 0.0 {
                    let arc: Vec<Pos2> = (0..=32).map(|i| c + egui::Vec2::angled(-std::f32::consts::FRAC_PI_2 + i as f32 / 32.0 * k * std::f32::consts::TAU) * 5.0).collect();
                    ui.painter().add(egui::Shape::line(arc, Stroke::new(1.5, tone(k))));
                }
            }
            if let Some(left) = gauge_left(context) {
                ui.label(RichText::new(left).font(Theme::mono(t.text_xs - 1.0)).color(t.fg_muted));
                // apart from the buttons before it
                let (line, _) = ui.allocate_exact_size(vec2(9.0, 16.0), Sense::hover());
                ui.painter().vline(line.center().x, line.y_range(), Stroke::new(1.0, t.line));
            }
            // the limit nearest to running out, once it's past half
            if let Some((text, k)) = gauge_limit(limits) {
                let galley = ui.painter().layout_no_wrap(text, Theme::mono(t.text_xs), tone(k));
                let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(10.0, 4.0), Sense::hover());
                ui.painter().rect(rect, CornerRadius::same((rect.height() / 2.0) as u8), tone(k).gamma_multiply(0.12), Stroke::new(1.0, tone(k).gamma_multiply(0.4)), StrokeKind::Inside);
                ui.painter().galley(rect.min + vec2(5.0, 2.0), galley, tone(k));
            }
        })
        .response;
    r.on_hover_text(said.join("\n"));
}

/// A reply's numbers on one quiet strip: each part an icon, a value and what it is (muted), thin
/// lines between them, each saying more on hover. Past `width` the strip ends with what fits
/// (the rest on hover over its end).
fn strip(ui: &mut Ui, t: &Theme, parts: &[(Option<&str>, String, String, String)], width: f32) {
    let galleys: Vec<_> = parts
        .iter()
        .map(|(icon, value, what, _)| {
            let mut job = LayoutJob::default();
            if let Some(icon) = icon {
                job.append(icon, 0.0, TextFormat::simple(FontId::proportional(t.text_xs), t.fg_muted));
            }
            job.append(value, if icon.is_some() { 3.0 } else { 0.0 }, TextFormat::simple(Theme::mono(t.text_xs - 0.5), t.fg_text.gamma_multiply(0.85)));
            if !what.is_empty() {
                job.append(what, 3.0, TextFormat::simple(FontId::proportional(t.text_xs - 0.5), t.fg_muted));
            }
            ui.painter().layout_job(job)
        })
        .collect();
    const PAD: f32 = 7.0;
    let height = galleys.iter().map(|g| g.size().y).fold(0.0, f32::max) + 6.0;
    // as many as fit
    let (mut w, mut shown) = (0.0, 0);
    for g in &galleys {
        if w + g.size().x + 2.0 * PAD > width.max(60.0) && shown > 0 {
            break;
        }
        w += g.size().x + 2.0 * PAD;
        shown += 1;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let painter = ui.painter();
    let mut x = rect.left();
    for (i, g) in galleys.iter().take(shown).enumerate() {
        let part = Rect::from_min_size(pos2(x, rect.top()), vec2(g.size().x + 2.0 * PAD, height));
        if i > 0 {
            painter.vline(part.left(), part.y_range().shrink(5.0), Stroke::new(1.0, t.line));
        }
        painter.galley(pos2(part.left() + PAD, part.center().y - g.size().y / 2.0), g.clone(), t.fg_text);
        let mut hover = parts[i].3.clone();
        if i + 1 == shown && shown < parts.len() {
            for (_, value, what, _) in &parts[shown..] {
                hover = format!("{hover}\n{value} {what}");
            }
        }
        ui.interact(part, ui.scope_id().with(("strip", i, rect.min.x.to_bits(), rect.min.y.to_bits())), Sense::hover()).on_hover_text(hover);
        x = part.right();
    }
}

/// A quiet button that reads as text: a small icon and a word, muted, lit on hover; no border.
fn quiet(ui: &mut Ui, t: &Theme, icon: Option<&str>, label: &str) -> egui::Response {
    let mut job = LayoutJob::default();
    let font = FontId::proportional(t.text_xs);
    if let Some(icon) = icon {
        job.append(icon, 0.0, TextFormat::simple(FontId::proportional(t.text_xs + 1.0), Color32::WHITE));
    }
    if !label.is_empty() {
        job.append(label, if icon.is_some() { 4.0 } else { 0.0 }, TextFormat::simple(font, Color32::WHITE));
    }
    let galley = ui.painter().layout_job(job);
    let (rect, r) = ui.allocate_exact_size(galley.size() + vec2(10.0, 6.0), Sense::click());
    let k = kit::hover(ui, t, &r);
    if k > 0.0 {
        ui.painter().rect_filled(rect, t.radius_sm, Theme::mix(t.bg_panel, t.fg_text, 0.06 * k));
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, Theme::mix(t.fg_muted, t.fg_text, k));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A reply's commands as one row (AI Elements' Tool, closed): their state, how many, the
/// latest as people say it, and a caret that opens the list.
fn steps_row(ui: &mut Ui, t: &Theme, steps: &[Step], progress: f32, project: &Project, elapsed: Option<u64>) -> egui::Response {
    let failed = steps.iter().filter(|s| s.state == StepState::Failed).count();
    let state = if failed > 0 {
        StepState::Failed
    } else if steps.iter().any(|s| s.state == StepState::Running) {
        StepState::Running
    } else {
        StepState::Done
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let k = kit::hover(ui, t, &resp);
    let painter = ui.painter();
    let live = elapsed.is_some();
    let y = rect.center().y;
    paint_state(ui, t, pos2(rect.left() + 16.0, y), if live && failed == 0 { StepState::Running } else { state });
    let count = if steps.len() == 1 { tr!("1 step").to_string() } else { tr!("{} steps", steps.len()) };
    let end = rect.right_center() - vec2(29.0, 0.0);
    let right = elapsed.map_or(end.x, |s| clock_label(ui, t, end, s));
    let mut x = rect.left() + 32.0;
    if !live || failed > 0 {
        let (said, _) = kit::fit_text(painter, pos2(x, y), Align2::LEFT_CENTER, count, t.small(), t.fg_text, right - x);
        x = said.right() + 8.0;
    }
    // the ones that failed, on a red chip
    if failed > 0 {
        let galley = painter.layout_no_wrap(tr!("{} failed", failed), FontId::proportional(t.text_xs), t.error);
        let chip = Rect::from_min_size(pos2(x, y - galley.size().y / 2.0 - 2.0), galley.size() + vec2(12.0, 4.0));
        painter.rect(chip, CornerRadius::same((chip.height() / 2.0) as u8), t.error.gamma_multiply(0.12), Stroke::new(1.0, t.error.gamma_multiply(0.35)), StrokeKind::Inside);
        painter.galley(chip.min + vec2(6.0, 2.0), galley, t.error);
        x = chip.right() + 8.0;
    }
    if right - x > 24.0 {
        if live {
            let doing = match steps.iter().rev().find(|s| s.state == StepState::Running) {
                Some(s) if s.label.starts_with("snapshot") => tr!("Looking at the preview").to_string(),
                Some(s) if s.label == "listen" => tr!("Listening").to_string(),
                Some(s) if s.label.starts_with("generate image") || s.label.starts_with("generation status") => tr!("Asking for pictures").to_string(),
                Some(s) if !s.label.split(' ').next().is_some_and(|w| w.contains('.')) => tr!("Reading the project").to_string(),
                Some(s) => tr!("Building · {}", describe(&s.label, project).0),
                None => tr!("Thinking").to_string(),
            };
            shimmer(ui, t, pos2(x, y), right, &doing);
        } else if let Some(last) = steps.last() {
            let (title, detail) = describe(&last.label, project);
            let line = if detail.is_empty() { title } else { format!("{title} · {detail}") };
            kit::fit_text(painter, pos2(x, y), Align2::LEFT_CENTER, &line, t.small(), t.fg_muted, right - x);
        }
    }
    kit::icon_turned(painter, pos2(rect.right() - 14.0, y), icons::CARET_DOWN, 12.0, Theme::mix(t.fg_muted, t.fg_text, k), (progress - 1.0) * std::f32::consts::FRAC_PI_2);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// One command in an open row: its state, what it did and to what (as people say it; the
/// command itself on hover), what went wrong.
fn step_line(ui: &mut Ui, t: &Theme, step: &Step, project: &Project) {
    let (title, detail) = describe(&step.label, project);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
        paint_state(ui, t, rect.center(), step.state);
        let mut job = LayoutJob::default();
        job.append(&title, 0.0, TextFormat::simple(FontId::proportional(t.text_xs + 1.0), if step.state == StepState::Failed { t.error } else { t.fg_text }));
        if !detail.is_empty() {
            job.append(&detail, 8.0, TextFormat::simple(FontId::proportional(t.text_xs + 1.0), t.fg_muted));
        }
        let r = ui.add(Label::new(job).truncate().sense(Sense::hover()));
        r.on_hover_ui(|ui| {
            ui.label(RichText::new(&step.label).font(Theme::mono(t.text_xs)).color(t.fg_muted));
        });
    });
    if let Some(error) = &step.error {
        Frame::new().fill(t.error.gamma_multiply(0.08)).corner_radius(t.radius_sm).inner_margin(egui::Margin { left: 8, right: 8, top: 5, bottom: 5 }).outer_margin(egui::Margin { left: 22, right: 0, top: 0, bottom: 2 }).show(ui, |ui| {
            ui.add(Label::new(mono(t, error).color(t.error.gamma_multiply(0.9))).wrap().selectable(true));
        });
    }
}

/// A command's state at `c`: three dots while it runs, a check, a cross.
fn paint_state(ui: &Ui, t: &Theme, c: Pos2, state: StepState) {
    match state {
        StepState::Running => {
            for i in -1..=1 {
                let phase = if t.motion > 0.0 { (seconds() as f32 * 6.0 - i as f32 * 1.4).sin() } else { 0.0 };
                ui.painter().circle_filled(c + vec2(i as f32 * 5.0, -phase * 2.0), 1.8, t.accent.gamma_multiply(0.75 + phase * 0.25));
            }
            if t.motion > 0.0 {
                kit::animate(ui.ctx());
            }
        }
        StepState::Done => kit::icon_at(ui.painter(), c, icons::CHECK, 12.0, Theme::TONE_DONE),
        StepState::Failed => kit::icon_at(ui.painter(), c, icons::X, 12.0, t.error),
    }
}

/// What a problem card's buttons asked for.
struct Card {
    retry: bool,
    terminal: bool,
    copy: bool,
}

/// A problem as a card: what the provider said, what to do about it when Velo can tell, and
/// buttons to send the message again, open a terminal, copy what it said.
fn problem_card(ui: &mut Ui, t: &Theme, provider: Provider, text: &str, retry: bool) -> Card {
    let help = help(provider, text);
    let mut card = Card { retry: false, terminal: false, copy: false };
    Frame::new().fill(Theme::mix(t.bg_panel, t.error, 0.07)).stroke(Stroke::new(1.0, t.error.gamma_multiply(0.35))).corner_radius(t.radius_md).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(icons::WARNING).size(15.0).color(t.error));
            ui.label(RichText::new(tr!("{} couldn't answer", provider.name())).color(t.fg_text));
        });
        ui.add(Label::new(mono(t, text).color(t.fg_muted)).wrap().selectable(true));
        if let Some(help) = &help {
            ui.add(Label::new(small(t, help).color(t.fg_text)).wrap());
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = t.gap;
            if retry {
                card.retry = kit::action(ui, t, kit::Variant::Secondary, Some(icons::ARROW_CLOCKWISE), tr!("Retry")).on_hover_text(tr!("Send the same message again")).clicked();
            }
            if TERMINAL && help.is_some() && provider != Provider::Local {
                card.terminal = kit::action(ui, t, kit::Variant::Outline, Some(icons::TERMINAL_WINDOW), tr!("Open Terminal")).clicked();
            }
            kit::right(ui, |ui| card.copy = kit::icon_button(ui, t, icons::COPY, tr!("Copy what it said"), false).clicked());
        });
    });
    card
}

/// An arrow, up (send) or down (to the newest message).
fn arrow(painter: &egui::Painter, c: Pos2, ink: Color32, down: bool) {
    let d = if down { -1.0 } else { 1.0 };
    let s = Stroke::new(2.0, ink);
    painter.line_segment([c + vec2(0.0, 5.5 * d), c + vec2(0.0, -5.5 * d)], s);
    painter.line_segment([c + vec2(-4.5, -d), c + vec2(0.0, -5.5 * d)], s);
    painter.line_segment([c + vec2(4.5, -d), c + vec2(0.0, -5.5 * d)], s);
}

/// A section of the AI guide: a card whose header (a dot when it's ready, its name, what Velo
/// found, a chevron) opens and closes it; closed at first, as it was left after that.
fn guide_card(ui: &mut Ui, t: &Theme, name: &str, status: &str, ready: Option<bool>, add: impl FnOnce(&mut Ui)) {
    let id = egui::Id::unique(("guide card", name));
    let mut open = ui.data_mut(|d| d.get_persisted::<bool>(id)).unwrap_or(false);
    Frame::new().fill(Theme::mix(t.bg_panel, t.fg_text, 0.03)).corner_radius(t.radius_md).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), t.control_h + 2.0 * t.gap), Sense::click());
        let h = kit::hover(ui, t, &r);
        if h > 0.0 {
            ui.painter().rect_filled(rect, t.radius_md, Theme::mix(t.bg_panel, t.fg_text, 0.03 * h));
        }
        if r.clicked() {
            open = !open;
        }
        let mut x = rect.left() + t.pad;
        if let Some(ready) = ready {
            ui.painter().circle_filled(pos2(x + 4.0, rect.center().y), 3.5, if ready { Theme::TONE_DONE } else { t.fg_muted });
            x += 14.0;
        }
        let caret = pos2(rect.right() - t.pad - 6.0, rect.center().y);
        kit::icon_turned(ui.painter(), caret, icons::CARET_DOWN, 13.0, t.fg_muted, if open { 0.0 } else { -std::f32::consts::FRAC_PI_2 });
        let (named, _) = kit::fit_text(ui.painter(), pos2(x, rect.center().y), Align2::LEFT_CENTER, name, t.body(), t.fg_text, caret.x - 12.0 - x);
        kit::fit_text(ui.painter(), pos2(named.right() + t.gap * 2.0, rect.center().y), Align2::LEFT_CENTER, status, Theme::mono(t.text_xs), t.fg_muted, caret.x - 12.0 - named.right() - t.gap * 2.0);
        if open {
            Frame::new().inner_margin(egui::Margin { left: t.pad as i8, right: t.pad as i8, top: 0, bottom: t.pad as i8 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(t.gap, t.gap);
                add(ui);
            });
        }
    });
    ui.add_space(t.gap);
    ui.data_mut(|d| d.insert_persisted(id, open));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Item {
        Item::User(Message { text: text.into(), ..Default::default() })
    }

    #[test]
    fn each_prompt_captures_the_current_scene_even_for_identical_names() {
        let mut app = App::for_tests();
        let text = "Make it blue";
        let context = |app: &App| {
            let prompt = scenes::Scenes::capture(&app.session, text, &[]).prompt(text);
            let (prefix, words) = prompt.split_once("\n\n").unwrap();
            assert_eq!(words, text);
            let data: Value = serde_json::from_str(prefix.split_once(": ").unwrap().1).unwrap();
            data["scene"].clone()
        };
        assert_eq!(context(&app), Value::Null);
        let name = "Intro \"1\"";
        app.run("scene.add", json!({"name": name}));
        let first = context(&app);
        assert_eq!(first, json!({"id": app.session.active_scene, "name": name}));
        app.run("scene.add", json!({"name": name}));
        assert_ne!(context(&app)["id"], first["id"]);
        app.run("scene.select", json!({"scene": first["id"]}));
        assert_eq!(context(&app), first);
    }

    #[test]
    fn chat_bubbles_fit_short_messages_and_keep_line_spacing_with_mentions() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::for_tests();
        app.run("scene.add", json!({"name":"Intro"}));
        let t = &app.theme;
        t.apply(&ctx);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(460.0);
            let right = ui.max_rect().right();
            let mut msg = Message { text: "Ok".into(), ..Default::default() };
            let short = user_bubble(ui, t, &msg);
            assert!(short.width() < 80.0 && (short.right() - right).abs() < 1.0, "{short:?}");
            msg.text = "Use @Intro\nas a reference".into();
            let plain = user_bubble(ui, t, &msg);
            msg.scenes = Some(scenes::Scenes::capture(&app.session, &msg.text, &[]));
            let marked = user_bubble(ui, t, &msg);
            assert_eq!(plain.height(), marked.height());
            assert!(marked.height() >= short.height() + 20.0);
            msg.text = "Copy the colors from @Intro. ".repeat(10);
            let long = user_bubble(ui, t, &msg);
            assert!(long.width() <= 460.0 * 0.85 + 1.0 && long.height() > marked.height());
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn prompt_text_stays_put_between_keystrokes() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::for_tests();
        app.run("scene.add", json!({"name":"Intro"}));
        app.switch_workspace(Workspace::Chat);
        app.chat = Chat::offline(Provider::Local);
        app.settings.ai.provider = Provider::Local;
        app.chat.focus = true;
        app.theme.apply(&ctx);
        let mut origin = None;
        for ch in ["", "", "H", "", "e", "", "l", "", "l", "o", "", " ", "@", "I", "n", "t", "r", "o", ""] {
            let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 620.0))), ..Default::default() };
            if !ch.is_empty() {
                input.events.push(egui::Event::Text(ch.into()));
            }
            let out = ctx.run_ui(input, |ui| app.chat_panel(ui));
            if !app.chat.draft.is_empty() {
                let text = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(text) if text.galley.text() == app.chat.draft => Some(text),
                        _ => None,
                    })
                    .expect("the edited draft should be visible in the same frame");
                assert_eq!(*origin.get_or_insert(text.pos), text.pos);
                assert_eq!(text.galley.job.sections[0].format.color, app.theme.fg_text);
            }
            out.drop_without_applying_deltas();
        }
    }

    #[test]
    fn prompt_grows_by_one_line_at_a_time() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::for_tests();
        app.run("scene.add", json!({"name":"Intro"}));
        app.switch_workspace(Workspace::Chat);
        app.chat = Chat::offline(Provider::Local);
        app.settings.ai.provider = Provider::Local;
        let theme = app.theme.clone();
        theme.apply(&ctx);
        let mut height = |draft: &str| {
            app.chat.draft = draft.into();
            ctx.run_ui(egui::RawInput::default(), |ui| {
                kit::region(ui);
                ui.set_width(600.0);
                app.prompt_bar(ui, &theme);
            })
            .drop_without_applying_deltas();
            app.chat.composer.unwrap().height()
        };
        let empty = height("");
        let one = height("Make it blue");
        let two = height("Make it blue\nKeep the motion");
        assert!((empty - one).abs() <= 2.0, "{empty} vs {one}");
        assert!((20.0..=24.0).contains(&(two - one)), "{one} vs {two}");
        assert_eq!(height("Short"), one);
    }

    #[test]
    fn narrow_prompt_fits_model_effort_and_context() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::for_tests();
        let theme = app.theme.clone();
        theme.apply(&ctx);
        app.conversation().context = Context { used: Some(55000), window: Some(100000) };
        app.settings.ai.provider = Provider::Codex;
        Provider::Codex.model(&mut app.settings.ai).push_str("long-model-name-for-a-small-panel");
        app.settings.ai.effort = "xhigh".into();
        app.run("scene.add", json!({"name":"A long scene name that needs to be truncated"}));
        for mode in [Workspace::Studio, Workspace::Chat] {
            app.switch_workspace(mode);
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(264.0, 320.0))), ..Default::default() };
            ctx.run_ui(input, |ui| {
                kit::region(ui);
                let width = ui.available_width();
                app.prompt_bar(ui, &theme);
                let bar = app.chat.composer.unwrap();
                assert!(bar.width() <= width + 1.0, "{bar:?} in {width}");
            })
            .drop_without_applying_deltas();
        }
    }

    #[test]
    fn chat_arranges_only_edited_scenes_before_closing_undo() {
        let mut app = App::for_tests();
        app.settings.agent.edit = true;
        app.switch_workspace(Workspace::Chat);
        let mut ids = Vec::new();
        for name in ["Intro", "Verse", "Reference"] {
            app.run("scene.add", json!({ "name": name }));
            app.run("node.add", json!({ "kind": "velo.noise", "pos": [0, 0] }));
            app.run("node.add", json!({ "kind": "velo.output", "pos": [0, 0] }));
            ids.push(app.session.active_scene.clone().unwrap());
        }
        let before = app.session.project.clone();
        let (tx, events) = channel();
        let c = app.conversation();
        c.before = Some(before.clone());
        c.run = Some(Run::for_test(events));
        for id in &ids[..2] {
            let node = &before.scene(id).unwrap().nodes[0];
            app.agent_call("run_operator", &json!({ "id": "node.rename", "props": { "scene": id, "node": node.id, "name": "Clouds" } }), true).unwrap();
        }
        app.agent_call("query_project", &json!({"what": "scene", "scene": ids[2]}), true).unwrap();
        app.chat_poll();
        assert!(!crate::canvas::arrange(app.session.project.scene(&ids[0]).unwrap()).0.is_empty());
        tx.send(Event::Text("Done".into())).unwrap();
        drop(tx);
        app.chat_poll();
        for id in &ids[..2] {
            assert!(crate::canvas::arrange(app.session.project.scene(id).unwrap()).0.is_empty());
        }
        assert_eq!(app.session.active_scene.as_ref(), Some(&ids[2]));
        assert_eq!(app.session.active(), before.scene(&ids[2]));
        assert_eq!(app.chat.chats[0].after.as_ref(), Some(&app.session.project));
        app.session.run("edit.undo", json!({})).unwrap();
        assert_eq!(app.session.project, before);
    }

    #[test]
    fn chat_arranges_recipes_and_skips_concurrent_studio_edits() {
        let mut app = App::for_tests();
        app.settings.agent.edit = true;
        app.run("scene.add", json!({}));
        let manual = app.session.active_scene.clone().unwrap();
        let before = app.session.project.clone();
        let (tx, events) = channel();
        let c = app.conversation();
        c.before = Some(before);
        c.run = Some(Run::for_test(events));
        for kind in ["velo.noise", "velo.output"] {
            app.run("node.add", json!({ "kind": kind, "pos": [0, 0] }));
        }
        let manual_scene = app.session.active().unwrap().clone();
        let recipe = crate::templates::TEMPLATES[0].name;
        app.agent_call("use_recipe", &json!({ "name": recipe }), true).unwrap();
        assert!(app.chat.chats[0].edited.contains(&app.session.active().unwrap().id));
        drop(tx);
        app.chat_poll();
        assert_eq!(app.session.project.scene(&manual), Some(&manual_scene));
        assert!(crate::canvas::arrange(app.session.active().unwrap()).0.is_empty());
    }

    #[test]
    fn live_steps_fold_when_the_reply_finishes() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut app = App::for_tests();
        let theme = app.theme.clone();
        theme.apply(&ctx);
        let (tx, events) = channel();
        let c = app.conversation();
        c.run = Some(Run::for_test(events));
        c.started = Some(Instant::now());
        tx.send(Event::Tool("1".into(), "snapshot".into())).unwrap();
        c.take();
        let draw = |app: &mut App| {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                app.conversation_ui(ui, &theme, State::Working, &mut Actions::default());
            })
            .drop_without_applying_deltas();
            app.chat.heights.1[0]
        };
        let expanded = draw(&mut app);
        tx.send(Event::ToolDone("1".into(), None)).unwrap();
        app.conversation().take();
        app.conversation().run = None;
        let folded = draw(&mut app);
        assert!(expanded > folded + 10.0, "{expanded} -> {folded}");
    }

    #[test]
    fn commands_are_said_in_words_with_the_nodes_names() {
        let mut session = velo_core::Session::default();
        session.run("scene.add", json!({ "name": "Drop" })).unwrap();
        session.run("node.add", json!({ "kind": "velo.mesh", "name": "Monolith" })).unwrap();
        session.run("node.add", json!({ "kind": "velo.output" })).unwrap();
        let ids: Vec<String> = session.project.scenes[0].nodes.iter().map(|n| n.id.clone()).collect();
        let p = &session.project;
        let connect = format!("edge.connect {}", json!({ "from": [ids[0], 0], "to": [ids[1], 0] }));
        assert_eq!(describe(&connect, p), ("Connect".into(), "Monolith → Output".into()));
        assert_eq!(describe(r#"node.add {"kind":"velo.mesh","name":"Monolith"}"#, p).1, "Monolith · Mesh");
        let set = format!("node.set_param {}", json!({ "node": ids[0], "param": "spin", "value": 0.123_456 }));
        assert_eq!(describe(&set, p).1, "Monolith · spin = 0.12");
        assert_eq!(describe("query project", p), ("Read the project".into(), String::new()));
        assert_eq!(describe("describe node · velo.mesh", p), ("Read a node's guide".into(), "Mesh".into()));
        assert_eq!(describe("shell ls -la", p), ("Ran a command".into(), "ls -la".into()));
        // a node gone since: its id
        assert_eq!(describe(r#"edge.connect {"from":["n_gone",0],"to":["n_also",0]}"#, p).1, "n_gone → n_also");
    }

    #[test]
    fn a_reply_becomes_messages_steps_and_problems() {
        let (tx, events) = channel();
        let mut c = Conversation { run: Some(Run::for_test(events)), started: Some(Instant::now()), ..Default::default() };
        for e in [
            Event::Session("s1".into()),
            Event::Tool("a".into(), "list nodes".into()),
            Event::Tool("b".into(), "scene.add".into()),
            Event::ToolDone("a".into(), None),
            Event::Text("Building.".into()),
            Event::Tool("c".into(), "snapshot".into()),
            Event::ToolDone("c".into(), Some("no preview".into())),
            Event::Text("Failed to authenticate".into()),
            Event::Problem("Failed to authenticate".into()),
        ] {
            tx.send(e).unwrap();
        }
        assert!(!c.take(), "still on its way");
        assert_eq!(c.session.as_deref(), Some("s1"));
        drop(tx);
        assert!(c.take(), "done when the provider hangs up");
        let kinds: Vec<String> = c
            .items
            .iter()
            .map(|i| match i {
                Item::Steps(s) => format!("steps {}", s.iter().map(|s| format!("{:?}{}", s.state, s.error.as_deref().map(|e| format!(" ({e})")).unwrap_or_default())).collect::<Vec<_>>().join(",")),
                Item::Text { text, .. } => format!("text {text}"),
                Item::Problem(p) => format!("problem {p}"),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(kinds, ["steps Done,Running", "text Building.", "steps Failed (no preview)", "problem Failed to authenticate"]);
        assert!(help(Provider::ClaudeCode, "Failed to authenticate: OAuth session expired").is_some_and(|h| h.contains("claude auth login")));
        assert!(help(Provider::Local, "The local model didn't answer").is_some());
        assert!(help(Provider::ClaudeCode, "the shader didn't compile").is_none());
    }

    #[test]
    fn a_reply_that_went_wrong_can_be_sent_again() {
        let step = |state| Item::Steps(vec![Step { id: "1".into(), label: "node.add".into(), state, error: None }]);
        let end = Item::End { seconds: 1, steps: 1, tokens: None };
        let chat = |reply: Vec<Item>| Conversation { items: [vec![said("first"), Item::Text { text: "Done.".into(), shown: 5 }, end.clone(), said("rings")], reply].concat(), ..Default::default() };
        let again = |c: &Conversation| c.retry().map(|m| m.text.clone());
        assert_eq!(again(&chat(vec![Item::Problem("Failed to authenticate".into()), end.clone()])).as_deref(), Some("rings"));
        assert_eq!(again(&chat(vec![step(StepState::Failed), Item::Text { text: "It broke.".into(), shown: 9 }, end.clone()])).as_deref(), Some("rings"), "a command that failed");
        assert_eq!(again(&chat(vec![step(StepState::Done), Item::Text { text: "Done.".into(), shown: 5 }, end.clone()])), None, "one that went well");
        // a problem in an earlier reply doesn't count
        let earlier = Conversation { items: vec![said("a"), Item::Problem("no".into()), end.clone(), said("b"), Item::Text { text: "Fine.".into(), shown: 5 }, end], ..Default::default() };
        assert_eq!(again(&earlier), None);
    }

    #[test]
    fn conversations_are_kept_without_their_run() {
        let rings = Item::User(Message { text: "rings like this".into(), pictures: vec![PathBuf::from("a.jpg")], scenes: None });
        let c = Conversation { title: "Rings".into(), items: vec![rings, Item::Text { text: "Done.".into(), shown: 2 }, Item::End { seconds: 3, steps: 1, tokens: None }], ..Default::default() };
        let back: Vec<Conversation> = serde_json::from_str(&serde_json::to_string(&vec![c]).unwrap()).unwrap();
        assert_eq!(back[0].title, "Rings");
        assert!(matches!(&back[0].items[0], Item::User(m) if m.pictures == [PathBuf::from("a.jpg")]));
        assert!(matches!(back[0].items[1], Item::Text { shown: usize::MAX, .. }), "a reopened chat shows its text whole");
        // chats from before pictures: a message was its words alone
        let old: Item = serde_json::from_str(r#"{"User":"rings"}"#).unwrap();
        assert!(matches!(old, Item::User(m) if m.text == "rings" && m.pictures.is_empty()));
        assert_eq!(serde_json::to_string(&said("rings")).unwrap(), r#"{"User":{"text":"rings"}}"#);
    }
}
