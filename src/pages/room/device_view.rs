//! Page d'un boîtier (client Tauri 26.12 : `device-view.ts`) : ce qu'il
//! est et où, s'il envoie encore, ses chiffres sur la période et l'écart
//! avec sa salle, sa courbe face à la moyenne de la salle et à la consigne ;
//! pour un administrateur : renommer, changer de salle, supprimer.

use super::*;

/// Un boîtier muet depuis plus longtemps est « silencieux ».
const SILENT: i64 = 30 * 60_000;

/// « il y a 3 min », « il y a 2 h », « il y a 4 j ».
fn ago(ms: i64) -> String {
    let m = (ms.max(0) as f64 / 60_000.0).round() as i64;
    if m < 1 {
        return tr("à l'instant");
    }
    if m < 60 {
        return tr1("il y a {0} min", m);
    }
    let h = (m as f64 / 60.0).round() as i64;
    if h < 48 {
        return tr1("il y a {0} h", h);
    }
    tr1("il y a {0} j", (h as f64 / 24.0).round() as i64)
}

/// Salle du boîtier (son parent, s'il en est une).
fn room_of(e: &Node) -> Option<Node> {
    let t = app().tree()?;
    let p = e.parent_id?;
    t.nodes.iter().find(|n| n.id == p && n.kind == RoomKind::Room).cloned()
}

impl RoomPage {
    pub(super) fn render_device(&self, d: &DetailElement) {
        let a = app();
        let e = d.element.clone();
        let admin = a.session().map(|s| s.admin()).unwrap_or(false);
        let dark = theme::dark();
        let room = room_of(&e);
        a.set_page_name(&e.name());
        self.body.clear();
        *self.chart.borrow_mut() = None;
        *self.dial.borrow_mut() = None;
        *self.apply.borrow_mut() = None;

        // En-tête : retour, chemin, nom, actions d'administrateur
        let head = HBoxLayout::with_spacing(12);
        if a.can_go_back() {
            let back = ui::icon_button(StandardIcon::Back, &tr("Retour"));
            back.set_style(ButtonStyle::Flat);
            back.set_valign(Align::Center);
            back.clicked().connect(|_| app().back());
            head.add_widget(&back);
        }
        let titles = VBoxLayout::with_spacing(2);
        let crumbs = HBoxLayout::with_spacing(6);
        let kind = Badge::new(&tr("Boîtier"), Tone::Neutral);
        kind.set_valign(Align::Center);
        crumbs.add_widget(&kind);
        for anc in &d.ancestors {
            let sep = Icon::sized(StandardIcon::ChevronRight, 12);
            sep.set_tone(Tone::Dim);
            crumbs.add_widget(&sep);
            let name = anc.name.clone().unwrap_or_default();
            if anc.accessible {
                let b = PushButton::new(&name);
                b.set_style(ButtonStyle::Flat);
                let id = anc.id;
                b.clicked().connect(move |_| app().open_room(id));
                crumbs.add_widget(&b);
            } else {
                crumbs.add_widget(&ui::dim(&name));
            }
        }
        titles.add_widget(&crumbs);
        titles.add_widget(&Label::styled(&e.name(), TextStyle::LargeTitle));
        titles.set_hexpand(true);
        head.add_widget(&titles);
        if admin {
            let rename = ui::button(StandardIcon::Edit, &tr("Renommer"), ButtonStyle::Tonal);
            rename.set_valign(Align::Center);
            let n = e.clone();
            rename.clicked().connect(move |_| rename_dialog(&n));
            head.add_widget(&rename);
            let mv = ui::button(StandardIcon::Move, &if room.is_some() { tr("Changer de salle") } else { tr("Rattacher") }, ButtonStyle::Tonal);
            mv.set_valign(Align::Center);
            let n = e.clone();
            mv.clicked().connect(move |_| move_dialog(&n));
            head.add_widget(&mv);
            let del = ui::icon_button(StandardIcon::Delete, &tr("Supprimer le boîtier"));
            del.set_style(ButtonStyle::Flat);
            del.set_valign(Align::Center);
            del.set_foreground(Some(if dark { Color::hex("#ff99a4") } else { Color::hex("#c42b1c") }));
            let (id, name) = (e.id, e.name());
            del.clicked().connect(move |_| {
                let name = name.clone();
                ui::confirm(&tr1("Supprimer « {0} » ?", &name), &tr("Ses mesures ne seront plus reçues."), &tr("Supprimer"), true, move || {
                    let name = name.clone();
                    call(
                        move |a| a.delete::<serde_json::Value>(&format!("/rooms/{id}")),
                        move |_| {
                            app().toast(&tr1("« {0} » supprimé(e)", &name), Tone::Neutral);
                            app().reload_tree();
                            app().goto_top("rooms");
                        },
                    )
                });
            });
            head.add_widget(&del);
        }
        self.body.add_widget(&head);

        // Maintenant : sa température, s'il envoie encore ; les faits
        let (now_card, nv) = ui::panel("");
        let row = HBoxLayout::with_spacing(32);
        let temp = VBoxLayout::with_spacing(4);
        temp.add_widget(&Label::styled(&format!("{}°", format::t(e.temperature)), TextStyle::Display));
        let last = e.last_measurement.as_deref().and_then(format::parse_str);
        let now = chrono::Local::now();
        match last {
            None => temp.add_widget(&Badge::new(&format!("● {}", tr("Aucune mesure reçue")), Tone::Neutral)),
            Some(t) if (now - t).num_milliseconds() > SILENT => {
                let since = ago((now - t).num_milliseconds()).replace("il y a ", "");
                temp.add_widget(&Badge::new(&format!("● {}{}", tr("Silencieux depuis "), since), Tone::Warning));
            }
            _ => {}
        }
        row.add_widget(&temp);
        let facts = GridLayout::new();
        facts.set_horizontal_spacing(32);
        facts.set_vertical_spacing(10);
        facts.set_hexpand(true);
        let fact = |col: i32, rowi: i32, title: &str, value: &dyn Widget| {
            let b = VBoxLayout::with_spacing(2);
            b.add_widget(&ui::dim(title));
            b.add_widget(&Any(value.widget_id()));
            facts.add_widget(&b, rowi, col);
        };
        let last_text = match last {
            Some(t) => format!("{} · {}", format::ddmm_at_hhmm(Some(t)), ago((now - t).num_milliseconds())),
            None => "—".into(),
        };
        fact(0, 0, &tr("Dernière mesure"), &Label::new(&last_text));
        match &room {
            Some(r) => {
                let b = PushButton::new(&r.name());
                b.set_style(ButtonStyle::Link);
                b.set_halign(Align::Start);
                let rid = r.id;
                b.clicked().connect(move |_| app().open_room(rid));
                fact(1, 0, &tr("Salle"), &b);
            }
            None => {
                let b = Badge::new(&tr("Non rattaché"), Tone::Warning);
                b.set_halign(Align::Start);
                fact(1, 0, &tr("Salle"), &b);
            }
        }
        let sp = room.as_ref().and_then(|r| r.setpoint_value()).or(e.setpoint_value());
        fact(0, 1, &tr("Consigne de la salle"), &Label::new(&sp.map(|v| format::with_symbol(Some(v))).unwrap_or_else(|| "—".into())));
        fact(1, 1, &tr("Identifiant"), &Label::styled(&format!("#{}", e.id), TextStyle::Monospace));
        row.add_widget(&facts);
        nv.add_widget(&row);
        self.body.add_widget(&now_card);

        // Sur la période : ses chiffres et l'écart avec sa salle
        let stats = GridLayout::new();
        stats.set_homogeneous(true);
        stats.set_horizontal_spacing(12);
        let mut cells = Vec::new();
        for (i, (icon, title)) in [
            (StandardIcon::ArrowDown, tr("Minimum")),
            (StandardIcon::ArrowUp, tr("Maximum")),
            (StandardIcon::Chart, tr("Moyenne")),
            (StandardIcon::Activity, tr("Écart avec la salle")),
        ]
        .into_iter()
        .enumerate()
        {
            let (card, v) = ui::panel("");
            let h = HBoxLayout::with_spacing(6);
            let ic = Icon::sized(icon, 14);
            ic.set_tone(Tone::Dim);
            h.add_widget(&ic);
            h.add_widget(&ui::dim(&title));
            v.add_widget(&h);
            let value = Label::styled("—", TextStyle::Numeric);
            v.add_widget(&value);
            let note = ui::dim("");
            note.set_visible(false);
            v.add_widget(&note);
            stats.add_widget(&card, 0, i as i32);
            cells.push((value, note, card));
        }
        self.body.add_widget(&stats);

        // Sa courbe, la moyenne de sa salle, la consigne
        let (cc, cv) = ui::panel("");
        let ch = HBoxLayout::with_spacing(10);
        let ci = Icon::sized(StandardIcon::Chart, 16);
        ci.set_tone(Tone::Accent);
        ch.add_widget(&ci);
        let ct = Label::styled(&tr("Courbe"), TextStyle::Heading);
        ct.set_hexpand(true);
        ch.add_widget(&ct);
        let periods = SegmentedControl::new(&["24 h", &tr("7 j"), &tr("30 j")]);
        periods.set_current_index(Some(match self.hours.get() {
            168 => 1,
            720 => 2,
            _ => 0,
        }));
        periods.current_index_changed().connect(|i| {
            let p = page();
            p.hours.set([24, 168, 720][i.unwrap_or(0)]);
            p.range.set(None);
            p.load_device_history();
        });
        ch.add_widget(&periods);
        cv.add_widget(&ch);
        let chart = chart::LineChart::new(300);
        chart.set_empty_text(&tr("Chargement…"));
        cv.add_widget(&chart);
        self.body.add_widget(&cc);
        *self.chart.borrow_mut() = Some(chart);
        *self.device_cells.borrow_mut() = cells;
    }

    pub(super) fn load_device_history(&self) {
        let Some(id) = self.id.get() else { return };
        let room = self.detail.borrow().as_ref().and_then(|d| room_of(&d.element));
        let room_id = room.map(|r| r.id);
        let (s0, s1) = self.period();
        let start = Local.timestamp_millis_opt(s0).single().unwrap();
        let end = Local.timestamp_millis_opt(s1).single().unwrap();
        let gen = self.generation.get();
        request(
            move |a| {
                let q = [("start", format::instant(start)), ("end", format::instant(end)), ("points", "400".to_string())];
                let own: History = a.get(&format!("/climate/{id}/history"), &q)?;
                let room = match room_id {
                    Some(r) => Some(a.get::<History>(&format!("/climate/{r}/history"), &q)?),
                    None => None,
                };
                Ok((own, room))
            },
            move |r| {
                let p = page();
                if p.generation.get() != gen || p.id.get() != Some(id) {
                    return;
                }
                let Some(chart) = p.chart.borrow().clone() else { return };
                let dark = theme::dark();
                let (own, room) = match r {
                    Ok(x) => x,
                    Err(e) => {
                        chart.set_empty_text(&e.message);
                        chart.set_series(Vec::new());
                        return;
                    }
                };
                let mine = chart::points_of(&own.average);
                let theirs = room.as_ref().map(|h| chart::points_of(&h.average)).unwrap_or_default();
                let sps = if own.setpoints.is_empty() { room.as_ref().map(|h| chart::points_of(&h.setpoints)).unwrap_or_default() } else { chart::points_of(&own.setpoints) };
                // Chiffres de la période
                let vals: Vec<f64> = mine.iter().map(|p| p.1).collect();
                let (min, max, avg) = if vals.is_empty() {
                    (None, None, None)
                } else {
                    (
                        vals.iter().copied().reduce(f64::min),
                        vals.iter().copied().reduce(f64::max),
                        Some(vals.iter().sum::<f64>() / vals.len() as f64),
                    )
                };
                let room_avg = if theirs.is_empty() { None } else { Some(theirs.iter().map(|p| p.1).sum::<f64>() / theirs.len() as f64) };
                // Seul boîtier de la salle : la moyenne de la salle, c'est lui.
                let alone = room.as_ref().map(|h| h.devices.len() <= 1).unwrap_or(true);
                let offset = match (avg, room_avg) {
                    (Some(a), Some(b)) if !alone => Some(a - b),
                    _ => None,
                };
                let has_room = room_id.is_some();
                {
                    let cells = p.device_cells.borrow();
                    for (i, v) in [min, max, avg].iter().enumerate() {
                        if let Some((l, _, _)) = cells.get(i) {
                            l.set_text(format::with_symbol(*v));
                        }
                    }
                    if let Some((l, note, card)) = cells.get(3) {
                        note.set_visible(true);
                        match offset {
                            Some(o) => {
                                l.set_text(format::delta(Some(o)));
                                let drifts = o.abs() >= 1.0;
                                note.set_text(if drifts {
                                    tr("Plus d'un degré d'écart en moyenne : le capteur dérive peut-être, ou il est mal placé.")
                                } else {
                                    tr("En moyenne, il mesure comme le reste de la salle.")
                                });
                                card.set_border(if drifts { Some((if dark { Color::hex("#e0a93a") } else { Color::hex("#b57a14") }, 1)) } else { None });
                            }
                            None => {
                                l.set_text("—");
                                note.set_text(if has_room { tr("Seul boîtier de la salle.") } else { tr("Pas de salle.") });
                            }
                        }
                    }
                }
                let mut series = Vec::new();
                if !mine.is_empty() {
                    series.push(chart::Series { area: true, width: 2.0, ..chart::Series::line(&tr("Ce boîtier"), theme::accent_shown(), mine) });
                }
                if offset.is_some() {
                    series.push(chart::Series::line(&tr("Moyenne de la salle"), chart::average_color(dark), theirs));
                }
                if !sps.is_empty() {
                    series.push(chart::setpoint_series(sps, dark));
                }
                if series.is_empty() {
                    chart.set_empty_text(&tr("Aucune mesure sur la période."));
                }
                chart.set_series(series);
            },
        );
    }
}

/// Renommer le boîtier.
fn rename_dialog(n: &Node) {
    let a = app();
    let d = Dialog::new(&a.win, &tr("Renommer le boîtier"));
    d.set_width(420);
    let v = VBoxLayout::with_spacing(8);
    let field = LineEdit::new();
    field.set_text(&n.name());
    v.add_widget(&ui::field(&tr("Nom"), &field, ""));
    d.set_content(&v);
    d.add_button("save", &tr("Enregistrer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let (dd, id, parent) = (d.clone(), n.id, n.parent_id);
    d.response().connect(move |b| {
        dd.close();
        if b != "save" {
            return;
        }
        let name = field.text().trim().to_string();
        if name.is_empty() {
            return;
        }
        call(
            move |a| a.put::<_, Node>(&format!("/hierarchy/elements/{id}"), &serde_json::json!({ "name": name, "parentId": parent })),
            |_| {
                app().toast(&tr("Boîtier renommé"), Tone::Neutral);
                app().reload_tree();
                page().refresh();
            },
        );
    });
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    d.show();
}

/// Rattacher le boîtier à une autre salle (ou le détacher).
fn move_dialog(n: &Node) {
    let a = app();
    let Some(tree) = a.tree() else { return };
    let current = n.parent_id;
    let attached = room_of(n).is_some();
    let d = Dialog::new(&a.win, &if attached { tr("Changer de salle") } else { tr("Rattacher à une salle") });
    d.set_width(460);
    let v = VBoxLayout::with_spacing(8);
    let ix = crate::model::Index::new(&tree);
    let label = |r: &Node| {
        let mut path: Vec<String> = ix.ancestors(r.id).iter().map(|a| a.name()).collect();
        path.reverse();
        path.push(r.name());
        path.join(" › ")
    };
    let mut rooms: Vec<(String, i64)> = tree.nodes.iter().filter(|r| r.kind == RoomKind::Room).map(|r| (label(r), r.id)).collect();
    rooms.sort_by_key(|r| r.0.to_lowercase());
    let mut labels = vec![tr("Aucune (détaché)")];
    let mut ids: Vec<Option<i64>> = vec![None];
    for (l, i) in rooms {
        labels.push(l);
        ids.push(Some(i));
    }
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let combo = ComboBox::new(&refs);
    combo.set_current_index(Some(ids.iter().position(|i| *i == current && current.is_some()).unwrap_or(0)));
    v.add_widget(&ui::field(&tr("Salle"), &combo, ""));
    v.add_widget(&ui::dim(&tr("Ses mesures compteront dans la salle choisie et il recevra sa consigne.")));
    d.set_content(&v);
    d.add_button("save", &tr("Enregistrer"), ButtonRole::Default);
    d.add_button("cancel", &tr("Annuler"), ButtonRole::Cancel);
    let (dd, id) = (d.clone(), n.id);
    d.response().connect(move |b| {
        dd.close();
        if b != "save" {
            return;
        }
        let parent = combo.current_index().and_then(|i| ids.get(i).copied().flatten());
        call(
            move |a| a.put::<_, Node>(&format!("/hierarchy/elements/{id}/parent"), &serde_json::json!({ "parentId": parent })),
            |_| {
                app().toast(&tr("Boîtier déplacé"), Tone::Neutral);
                app().reload_tree();
                page().refresh();
            },
        );
    });
    let dd = d.clone();
    d.rejected().connect(move |_| dd.close());
    d.show();
}
