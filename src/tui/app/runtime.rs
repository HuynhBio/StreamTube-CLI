use super::*;

pub(super) fn initial_route(settings: &Settings) -> Route {
    match settings.start_page.as_str() {
        "subscriptions" => Route::Subscriptions,
        "history" => Route::History,
        "library" => Route::Library,
        "offline" => Route::Offline,
        _ => Route::Home,
    }
}

pub(super) fn fetch_generic_route(route: &Route) -> Result<(Option<String>, Vec<VideoItem>)> {
    match route {
        Route::Shorts(id) => {
            let (vids, _) = innertube::shorts_feed(None, id.as_deref())?;
            Ok((Some("Shorts".to_string()), vids))
        }
        Route::Watch { id, .. } => {
            let wn = innertube::watch_next(id, None)?;
            let mut vids = vec![VideoItem {
                id: id.clone(),
                title: wn.title.clone(),
                channel_name: wn.channel.name.clone(),
                channel_id: Some(wn.channel.id.clone()),
                views_text: Some(wn.views_text.clone()),
                published_text: Some(wn.date_text.clone()),
                thumbnail: format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"),
                ..Default::default()
            }];
            for item in wn.related {
                if let Item::Video(rel) = item {
                    vids.push(rel);
                }
            }
            Ok((Some(wn.title), vids))
        }
        _ => Ok((None, Vec::new())),
    }
}

// ───────────────────────── Terminal Setup, Panic Hook & Event Loop ─────────────────────────

struct TerminalGuard {
    active: bool,
}

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode().context("enable terminal raw mode")?;
        let mut stdout = io::stdout();
        execute!(
            stdout,
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste
        )
        .context("enter alternate screen")?;
        Ok(Self { active: true })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        if self.active {
            restore_terminal_now();
            self.active = false;
        }
    }
}

fn restore_terminal_now() {
    let _ = disable_raw_mode();
    let mut stdout = io::stdout();
    // Ensure no stale Kitty Graphics inline video image remains on exit or panic.
    let del_kitty = crate::tui::kitty_video::format_delete_sequence(
        crate::tui::kitty_video::KITTY_VIDEO_IMAGE_ID,
    );
    let _ = io::Write::write_all(&mut stdout, del_kitty.as_bytes());
    let _ = execute!(
        stdout,
        DisableBracketedPaste,
        DisableMouseCapture,
        LeaveAlternateScreen
    );
    let _ = crossterm::execute!(stdout, crossterm::cursor::Show);
    let _ = io::Write::flush(&mut stdout);
}

fn install_panic_hook() {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal_now();
        prev(info);
    }));
}

/// Starts the 0%-idle-CPU event-driven TUI loop.
pub fn run_tui(initial_incognito: bool) -> Result<()> {
    install_panic_hook();
    // Capture the host terminal window handle early before any native `mpv` window spawns.
    crate::tui::video_embed::capture_host_terminal_handle();
    let (work_tx, work_rx) = unbounded::<WorkResult>();
    let bus_rx = events::subscribe();

    let mut app = TuiApp::new(work_tx, initial_incognito);
    if let Some(port) = crate::core::ssh_audio::active_port() {
        app.push_toast(
            format!("🔊 SSH Audio Bridge: 127.0.0.1:{port} (ssh -L {port}:127.0.0.1:{port})"),
            Vec::new(),
            Duration::from_secs(6),
        );
    }

    let guard = TerminalGuard::enter()?;
    let mut terminal: Terminal<CrosstermBackend<Stdout>> =
        Terminal::new(CrosstermBackend::new(io::stdout())).context("init ratatui terminal")?;
    terminal.clear()?;

    let stop_reader = Arc::new(AtomicBool::new(false));
    let pause_reader = Arc::new(AtomicBool::new(false));
    let (term_tx, term_rx) = unbounded::<TermEvent>();
    spawn_term_reader(term_tx, Arc::clone(&stop_reader), Arc::clone(&pause_reader));

    let mut kitty_presenter = crate::tui::kitty_video::KittyVideoPresenter::new();
    let mut dirty = true;
    loop {
        if dirty {
            // Drain any queued bus/work events before painting so high-frequency `MpvEvent::Frame`
            // bursts coalesce into a single smooth frame instead of a 100+ Hz redraw storm.
            while let Ok(ev) = bus_rx.try_recv() {
                app.handle_app_event(ev);
            }
            while let Ok(res) = work_rx.try_recv() {
                app.handle_work_result(res);
            }

            // Wrap Ratatui diff + Kitty Graphics upload in DEC Mode 2026 Synchronized Output
            // so Kitty, Ghostty, WezTerm, Alacritty, and Foot present UI + video atomically
            // in one VSync frame with zero flicker or tearing.
            {
                let mut out = io::stdout().lock();
                let _ = io::Write::write_all(&mut out, b"\x1b[?2026h");
            }
            terminal.draw(|frame| app.draw(frame))?;
            app.flush_kitty_video(&mut kitty_presenter);
            {
                let mut out = io::stdout().lock();
                let _ = io::Write::write_all(&mut out, b"\x1b[?2026l");
                let _ = io::Write::flush(&mut out);
            }
            dirty = false;
        }

        if app.should_quit {
            break;
        }

        let wait = app
            .next_deadline()
            .map(|d| d.saturating_duration_since(Instant::now()));

        if let Some(dur) = wait {
            let tick = crossbeam_channel::after(dur);
            select! {
                recv(term_rx) -> msg => {
                    if let Ok(ev) = msg {
                        if matches!(ev, TermEvent::Resize(_, _)) {
                            kitty_presenter.clear();
                        }
                        handle_term_event(&mut app, ev);
                        dirty = true;
                    }
                }
                recv(bus_rx) -> msg => {
                    if let Ok(ev) = msg
                        && app.handle_app_event(ev)
                    {
                        dirty = true;
                    }
                }
                recv(work_rx) -> msg => {
                    if let Ok(res) = msg {
                        app.handle_work_result(res);
                        dirty = true;
                    }
                }
                recv(tick) -> _ => {
                    if app.tick_timers(Instant::now()) {
                        dirty = true;
                    }
                }
            }
        } else {
            select! {
                recv(term_rx) -> msg => {
                    if let Ok(ev) = msg {
                        if matches!(ev, TermEvent::Resize(_, _)) {
                            kitty_presenter.clear();
                        }
                        handle_term_event(&mut app, ev);
                        dirty = true;
                    }
                }
                recv(bus_rx) -> msg => {
                    if let Ok(ev) = msg
                        && app.handle_app_event(ev)
                    {
                        dirty = true;
                    }
                }
                recv(work_rx) -> msg => {
                    if let Ok(res) = msg {
                        app.handle_work_result(res);
                        dirty = true;
                    }
                }
            }
        }

        while let Ok(ev) = term_rx.try_recv() {
            handle_term_event(&mut app, ev);
            dirty = true;
        }
        while let Ok(ev) = bus_rx.try_recv() {
            if app.handle_app_event(ev) {
                dirty = true;
            }
        }
        while let Ok(res) = work_rx.try_recv() {
            app.handle_work_result(res);
            dirty = true;
        }
        if app.tick_timers(Instant::now()) {
            dirty = true;
        }
    }

    stop_reader.store(true, Ordering::SeqCst);
    app.players.shutdown_all();
    app.save_pinned_tabs();
    drop(guard);
    Ok(())
}

fn handle_term_event(app: &mut TuiApp, ev: TermEvent) {
    match ev {
        TermEvent::Key(k) => app.handle_key(k),
        TermEvent::Mouse(m) => app.handle_mouse(m),
        TermEvent::Paste(text) => app.handle_paste(text),
        TermEvent::Resize(_, _) | TermEvent::FocusGained | TermEvent::FocusLost => {}
    }
}

fn spawn_term_reader(
    tx: Sender<TermEvent>,
    stop: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
) {
    let _ = std::thread::Builder::new()
        .name("tui-input".into())
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                if pause.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                match event::poll(Duration::from_millis(250)) {
                    Ok(true) => {
                        if pause.load(Ordering::Relaxed) {
                            continue;
                        }
                        if let Ok(ev) = event::read()
                            && tx.send(ev).is_err()
                        {
                            break;
                        }
                    }
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        });
}

