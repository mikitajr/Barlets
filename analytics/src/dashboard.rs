//! Server-rendered aggregate statistics. The document makes no subrequests.
use std::fmt::Write;

#[derive(Default, Debug, Clone)]
pub struct Data {
    /// UTC day number since 1970-01-01, inclusive.
    pub today: i64,
    pub days: u32,
    /// Omit days without reports. A reported zero is meaningful.
    pub daily: Vec<Day>,
    pub versions: Vec<Count>,
    pub packages: Vec<Count>,
    pub modules: Vec<Count>,
    /// Lifetime counters, independent of the selected period. None if unavailable.
    pub releases: Option<Vec<Release>>,
    /// UNIX seconds when the displayed counters were fetched.
    pub downloads_at: Option<i64>,
    /// A refresh failed and we are showing the last successful snapshot.
    pub downloads_stale: bool,
    pub downloads_error: Option<DownloadError>,
}

#[derive(Clone, Copy, Debug)]
pub enum DownloadError {
    Network,
    RateLimit,
    Http(u16),
    Unexpected,
}

impl DownloadError {
    fn explain(self) -> String {
        match self {
            Self::Network => "Не удалось установить соединение с GitHub.".into(),
            Self::RateLimit => "GitHub временно ограничил число запросов.".into(),
            Self::Http(code) => format!("GitHub вернул ошибку HTTP {code}."),
            Self::Unexpected => "Получен неполный ответ GitHub.".into(),
        }
    }
}

#[derive(Default, Debug, Clone)]
pub struct Day {
    pub day: i64,
    pub reporting: u64,
    pub active: u64,
    pub first_seen: u64,
    pub launches: u64,
}

/// One contribution per reporting installation per UTC day for this label.
#[derive(Default, Debug, Clone)]
pub struct Count {
    pub label: String,
    pub count: u64,
}

#[derive(Default, Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct Release {
    pub tag: String,
    pub exe: u64,
    pub zip: u64,
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

// Gregorian calendars repeat every 400 years. 2000-01-01 was UNIX day 10957.
fn date(day: i64, year: bool) -> String {
    let n = day - 10_957;
    let mut y = 2000 + 400 * n.div_euclid(146_097);
    let mut left = n.rem_euclid(146_097);
    let leap = |y: i64| i64::from(y % 4 == 0 && (y % 100 != 0 || y % 400 == 0));
    while left >= 365 + leap(y) {
        left -= 365 + leap(y);
        y += 1;
    }
    let names = [
        "янв", "фев", "мар", "апр", "май", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ];
    let mut m = 0;
    for length in [31, 28 + leap(y), 31, 30, 31, 30, 31, 31, 30, 31, 30] {
        if left < length {
            break;
        }
        left -= length;
        m += 1;
    }
    let mut label = format!("{} {}", left + 1, names[m]);
    if year {
        write!(label, " {y}").unwrap();
    }
    label
}

fn number(n: impl Into<u128>) -> String {
    let mut digits = n.into().to_string();
    for i in (1..digits.len()).rev().skip(2).step_by(3) {
        digits.insert(i, '\u{202f}');
    }
    digits
}

fn average(total: u128, days: usize) -> String {
    let tenths = (10 * total + days as u128 / 2) / days as u128;
    let mut label = number(tenths / 10);
    if !tenths.is_multiple_of(10) {
        write!(label, ",{}", tenths % 10).unwrap();
    }
    label
}

fn icon(path: &str) -> String {
    format!(r#"<svg class="icon" aria-hidden="true" viewBox="0 0 24 24"><path d="{path}"/></svg>"#)
}

pub fn render(data: &Data) -> String {
    let days = match data.days {
        7 | 90 => data.days,
        _ => 30,
    };
    let start = data.today - i64::from(days) + 1;
    let mut series = vec![None; days as usize];
    for day in &data.daily {
        if (start..=data.today).contains(&day.day) {
            series[(day.day - start) as usize] = Some(day);
        }
    }

    let mut out = String::with_capacity(32_768);
    write!(out, r##"<!doctype html><html lang="ru"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Аналитика Barlets</title><style>{}</style></head>
<body><header><div class="wrap row">
<div class="brand"><svg aria-hidden="true" viewBox="0 0 64 64"><rect x="1" y="1" width="62" height="62" rx="16" fill="#101013" stroke="#424248" stroke-width="2"/><rect x="10" y="15" width="44" height="14" rx="7" fill="#f6f6f7"/><rect x="10" y="35" width="30" height="14" rx="7" fill="#98999f"/></svg>Barlets<span>Аналитика</span></div>
<a class="refresh" href="/?days={days}" aria-label="Обновить данные">{}<span>Обновить</span></a>
</div></header>
<main class="wrap"><div class="row heading">
<div><h1>Активность</h1><p>{} — {} UTC</p></div>
<nav aria-label="Период активности">"##, include_str!("dashboard.css"),
        icon("M20 5v5h-5M4 19v-5h5M20 10a8.3 8.3 0 0 0-15-3M4 14a8.3 8.3 0 0 0 15 3"),
        date(start, true), date(data.today, true)).unwrap();
    for d in [7, 30, 90] {
        let attr = if d == days {
            " aria-current=\"page\""
        } else {
            ""
        };
        write!(out, r#"<a href="/?days={d}"{attr}>{d} дней</a>"#).unwrap();
    }
    out.push_str("</nav></div>");
    if series.iter().all(Option::is_none) {
        write!(out, r#"<section class="card empty">{}<h2>Нет отчётов за этот период</h2>
<p>Когда приложение отправит первые отчёты, здесь появятся запуски, активные установки и статистика по модулям, версиям и пакетам.</p></section>"#,
            icon("M3 19h18M6 14V9M12 14V4M18 14v-3")).unwrap();
    } else {
        activity(&mut out, start, &series);
        breakdowns(&mut out, data);
    }
    downloads(&mut out, data);
    if data.downloads_error.is_some() {
        out.push_str(r#"<script type="module" src="/counts.js"></script>"#);
    }
    out.push_str(r#"</main><footer class="wrap"><p>Для подсчёта установок используется новый идентификатор каждый день. Одна установка может попасть в отчёты за несколько дней.</p></footer></body></html>"#);
    out
}

fn activity(out: &mut String, start: i64, series: &[Option<&Day>]) {
    let reported = series.iter().flatten().count();
    let sum = |metric: fn(&Day) -> u64| {
        series
            .iter()
            .flatten()
            .map(|d| u128::from(metric(d)))
            .sum::<u128>()
    };
    out.push_str(r#"<section class="card activity" aria-label="Сводка"><div class="metrics">"#);
    for (title, value, caption, path) in [
        (
            "Запуски",
            number(sum(|d| d.launches)),
            "за период",
            "M6 4v16l13-8z",
        ),
        (
            "Активные",
            average(sum(|d| d.active), reported),
            "установок в день",
            "M3 12h4l3-9 4 18 3-9h4",
        ),
        (
            "С отчётами",
            average(sum(|d| d.reporting), reported),
            "установок в день",
            "M3 4h18v13H3zM12 17v3M8 20h8",
        ),
        (
            "Первые отчёты",
            number(sum(|d| d.first_seen)),
            "за период",
            "M12 3v18M3 12h18",
        ),
    ] {
        write!(
            out,
            r#"<div><span>{}{title}</span><strong>{value}</strong><small>{caption}</small></div>"#,
            icon(path)
        )
        .unwrap();
    }
    out.push_str(r#"</div><div class="legend"><span class="bars">Запуски</span><span class="line">Активные установки</span>"#);
    if reported < series.len() {
        out.push_str(r#"<span class="missing">Нет данных</span>"#);
    }
    out.push_str("</div>");
    chart(out, start, series);
    write!(out, r#"<p class="note">Данные за сегодня неполные. Отчёты за предыдущие шесть дней ещё могут поступать.</p>
<details><summary>По дням <small>Дней с отчётами — {reported} из {}</small></summary>
<p>Средние рассчитаны по дням с отчётами, включая неполный день. Установка считается активной, если с приложением взаимодействовали. Отчёт может поступить и от приложения, которое просто оставили открытым. Дата первого отчёта может отличаться от даты установки.</p>
<div class="scroll" tabindex="0" role="region" aria-label="Данные по дням"><table aria-label="Активность по дням UTC"><thead><tr><th>Дата</th><th>Запуски</th><th>Активные</th><th>С отчётами</th><th>Первые отчёты</th></tr></thead><tbody>"#, series.len()).unwrap();
    for (i, day) in series.iter().enumerate().rev() {
        write!(
            out,
            "<tr><th scope=\"row\">{}</th>",
            date(start + i as i64, false)
        )
        .unwrap();
        if let Some(d) = day {
            for n in [d.launches, d.active, d.reporting, d.first_seen] {
                write!(out, "<td>{}</td>", number(n)).unwrap();
            }
        } else {
            out.push_str("<td colspan=\"4\">Нет данных</td>");
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table></div></details></section>");
}

fn chart(out: &mut String, start: i64, series: &[Option<&Day>]) {
    // Each day occupies ten units. Y tick labels remain unscaled in HTML.
    let width = series.len() * 10;
    let peak = series
        .iter()
        .flatten()
        .map(|d| d.launches.max(d.active))
        .max()
        .unwrap_or(0);
    let increment = u128::from(peak).div_ceil(4).max(1);
    let scale = 10u128.pow(increment.ilog10()).div_ceil(2);
    let step = increment.div_ceil(scale) * scale;
    let hatch = width as f64 / 80.;
    let y = |value: u64| 200.0 - 50.0 * value as f64 / step as f64;
    let mut bars = String::new();
    let mut line = String::new();
    let mut dots = String::new();
    let mut gaps = String::new();
    let mut join = false;
    for (i, day) in series.iter().enumerate() {
        let x = i * 10 + 5;
        if let Some(d) = day {
            let active = y(d.active);
            if d.launches > 0 {
                write!(bars, "M{} 200V{:.1}h6V200Z", x - 3, y(d.launches)).unwrap();
            }
            write!(line, "{}{x} {active:.1}", if join { "L" } else { "M" }).unwrap();
            if series.len() <= 30 || !join || series.get(i + 1).is_none_or(Option::is_none) {
                write!(dots, "M{x} {active:.1}h0").unwrap();
            }
            join = true;
        } else {
            write!(gaps, "M{} 0h10v200h-10Z", x - 5).unwrap();
            join = false;
        }
    }

    out.push_str(r#"<div class="chart"><div class="ticks" aria-hidden="true">"#);
    for i in (0..=4).rev() {
        write!(out, "<span>{}</span>", number(i * step)).unwrap();
    }
    write!(out,r##"</div><svg viewBox="0 0 {width} 200" preserveAspectRatio="none" role="img" aria-labelledby="chart-title chart-desc">
<title id="chart-title">Запуски и активные установки по дням</title>
<desc id="chart-desc">Столбцы показывают запуски, линия — активные установки. Дни без данных заштрихованы. Точные значения в таблице «По дням».</desc>
<defs><pattern id="gap" width="{hatch}" height="12" patternUnits="userSpaceOnUse"><path d="M0 12L{hatch} 0" class="grid"/></pattern></defs>
<path d="M0 0H{width}M0 50H{width}M0 100H{width}M0 150H{width}M0 200H{width}" class="grid"/>
<path d="{gaps}" fill="url(#gap)"/><path d="{bars}" class="vol"/>
<path d="{line}" class="trend"/><path d="{dots}" class="trend points"/>
</svg><div class="dates" aria-hidden="true">"##).unwrap();
    for i in 0..=6 {
        let day = (i * (series.len() - 1) + 3) / 6;
        let pct = (day as f64 + 0.5) * 100. / series.len() as f64;
        write!(
            out,
            r#"<span style="left:clamp(18px,{pct:.2}%,100% - 18px)">{}</span>"#,
            date(start + day as i64, false)
        )
        .unwrap();
    }
    out.push_str("</div></div>");
}

fn breakdowns(out: &mut String, data: &Data) {
    out.push_str(r#"<section class="breakdowns"><h2>Использование</h2>
<p>Единица учёта — день работы одной установки. Повторные действия в одном модуле за день учитываются один раз.</p>
<div class="columns">"#);
    for (label, counts, path) in [
        (
            "Модули",
            &data.modules,
            "M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z",
        ),
        ("Версии", &data.versions, "M3 3h9l9 9-9 9-9-9zM8 8h.1"),
        (
            "Пакеты",
            &data.packages,
            "M12 2l9 5v10l-9 5-9-5V7zM3 7l9 5 9-5M12 12v10M8 5l9 5",
        ),
    ] {
        write!(
            out,
            r#"<section class="card rank"><h3>{}{label}</h3>"#,
            icon(path)
        )
        .unwrap();
        if counts.is_empty() {
            out.push_str("<p>Нет данных</p>");
        } else {
            let mut rows = counts.iter().collect::<Vec<_>>();
            rows.sort_by_key(|row| std::cmp::Reverse(row.count));
            let max = rows[0].count.max(1);
            out.push_str("<ul>");
            for row in rows {
                let w = row.count as f64 * 100. / max as f64;
                write!(
                    out,
                    r#"<li><span>{}</span><i style="--pct:{w:.2}%"></i><b>{}</b></li>"#,
                    escape(&row.label),
                    number(row.count)
                )
                .unwrap();
            }
            out.push_str("</ul>");
        }
        out.push_str("</section>");
    }
    out.push_str("</div></section>");
}

pub(crate) fn downloads(out: &mut String, data: &Data) {
    out.push_str(r#"<section class="downloads" id="github-counts"><div class="row"><h2>Скачивания GitHub</h2><span>За всё время</span></div>"#);
    let Some(releases) = data.releases.as_deref() else {
        let message = data.downloads_error.map_or_else(
            || "Не удалось получить данные GitHub.".into(),
            DownloadError::explain,
        );
        write!(
            out,
            r#"<p class="card">{message} Попробуйте обновить страницу позже.</p></section>"#
        )
        .unwrap();
        return;
    };
    let exe = releases.iter().map(|r| u128::from(r.exe)).sum::<u128>();
    let zip = releases.iter().map(|r| u128::from(r.zip)).sum::<u128>();
    let total = exe + zip;
    let share = exe as f64 * 100. / total.max(1) as f64;
    write!(
        out,
        r#"<div class="card"><div class="download-stats">
<div><span>Всего скачиваний</span><strong>{}</strong></div>
<div class="split"><div class="row"><span>EXE <b>{}</b></span><span>ZIP <b>{}</b></span></div>"#,
        number(total),
        number(exe),
        number(zip)
    )
    .unwrap();
    if total > 0 {
        write!(
            out,
            r#"<div class="track" style="--pct:{share:.2}%"></div>"#
        )
        .unwrap();
    }
    out.push_str(r#"</div></div><p class="download-meta"><span>Счётчик включает повторные скачивания и загрузки обновлений.</span>"#);
    if let Some(at) = data.downloads_at {
        let clock = at.rem_euclid(86_400);
        write!(
            out,
            "<span>Данные на {}, {:02}:{:02} UTC</span>",
            date(at.div_euclid(86_400), true),
            clock / 3600,
            clock / 60 % 60
        )
        .unwrap();
    }
    out.push_str("</p>");
    if data.downloads_stale {
        let message = data
            .downloads_error
            .map_or_else(|| "GitHub не ответил.".into(), DownloadError::explain);
        write!(
            out,
            r#"<p class="stale">{message} Показаны последние полученные данные.</p>"#
        )
        .unwrap();
    }
    if !releases.is_empty() {
        out.push_str(r#"<details><summary>По выпускам</summary>
<div class="scroll" tabindex="0" role="region" aria-label="Скачивания по выпускам"><table aria-label="Скачивания GitHub за всё время"><thead><tr><th>Выпуск</th><th>EXE</th><th>ZIP</th><th>Всего</th></tr></thead><tbody>"#);
        for release in releases {
            write!(
                out,
                r#"<tr><th scope="row">{}</th><td>{}</td><td>{}</td><td>{}</td></tr>"#,
                escape(&release.tag),
                number(release.exe),
                number(release.zip),
                number(u128::from(release.exe) + u128::from(release.zip))
            )
            .unwrap();
        }
        out.push_str("</tbody></table></div></details>");
    }
    out.push_str("</div></section>");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_failed_worker_fetch_uses_the_local_browser_fallback() {
        let mut data = Data {
            downloads_at: Some(90),
            releases: Some(vec![]),
            ..Default::default()
        };
        assert!(!render(&data).contains("<script"));
        data.downloads_error = Some(DownloadError::RateLimit);
        data.downloads_stale = true;
        let html = render(&data);
        assert!(html.contains("src=\"/counts.js\""));
        assert!(html.contains("id=\"github-counts\""));
        assert!(!html.contains("<script>"));
        assert!(!html.contains("https://api.github.com"));
    }

    #[test]
    fn github_errors_do_not_render_raw_upstream_messages() {
        for issue in [
            DownloadError::RateLimit,
            DownloadError::Http(502),
            DownloadError::Network,
            DownloadError::Unexpected,
        ] {
            let html = render(&Data {
                downloads_error: Some(issue),
                ..Data::default()
            });
            assert!(html.contains(&issue.explain()));
            assert!(!html.contains("<table"));
        }
    }

    #[test]
    fn no_reports_and_unavailable_downloads_are_not_zeroes() {
        let html = render(&Data {
            days: 7,
            ..Data::default()
        });
        assert!(html.contains("Нет отчётов за этот период"));
        assert!(html.contains("Не удалось получить данные GitHub"));
        assert!(!html.contains("<table"));
        assert_eq!(html.matches("aria-current=\"page\"").count(), 1);
        for days in [7, 30, 90] {
            assert!(html.contains(&format!("href=\"/?days={days}\"")));
        }
    }

    #[test]
    fn gaps_are_explicit_and_do_not_reduce_means() {
        let data = Data {
            days: 7,
            today: 2,
            daily: vec![
                Day {
                    day: 2,
                    reporting: 5,
                    active: 3,
                    ..Day::default()
                },
                Day {
                    day: 0,
                    reporting: 2,
                    active: 0,
                    ..Day::default()
                },
                Day {
                    day: -5,
                    launches: 999,
                    ..Day::default()
                },
            ],
            releases: Some(vec![]),
            ..Data::default()
        };
        let html = render(&data);
        assert!(html.contains(">1,5</strong>"));
        assert!(html.contains(">3,5</strong>"));
        assert_eq!(html.matches(">Нет данных</td>").count(), 5);
        assert!(html.contains(">0</td>"));
        assert!(html.contains("M45 200.0M65 50.0"));
        assert!(!html.contains("class=\"track\""));
        assert!(!html.contains(">999<"));
        assert!(html.contains("28 дек 1969"));
        assert!(html.contains("3 янв 1970"));
        assert!(!html.contains("Не удалось получить данные GitHub"));
    }

    #[test]
    fn dynamic_labels_are_text_and_html_is_self_contained() {
        let label = String::from("</td><script>'&\"</script>");
        let count = Count {
            label: label.clone(),
            count: 1,
        };
        let html = render(&Data {
            daily: vec![Day {
                reporting: 1,
                ..Day::default()
            }],
            versions: vec![count.clone()],
            packages: vec![count.clone()],
            modules: vec![count],
            releases: Some(vec![Release {
                tag: label,
                exe: 21,
                zip: 6,
            }]),
            ..Data::default()
        });
        assert_eq!(html.matches("&lt;script&gt;&#39;&amp;&quot;").count(), 4);
        assert!(html.contains(">27</strong>"));
        for forbidden in ["<script", " src=", "http:", "https:", "@import"] {
            assert!(!html.contains(forbidden));
        }
    }

    #[test]
    fn dates_cover_leap_years_and_month_boundaries() {
        assert_eq!(date(19782, true), "29 фев 2024");
        assert_eq!(date(19783, false), "1 мар");
        assert_eq!(date(0, true), "1 янв 1970");
    }

    #[test]
    fn download_time_uses_snapshot_seconds_utc_independent_of_period() {
        let mut data = Data {
            today: 19785,
            releases: Some(vec![]),
            downloads_at: Some(19782 * 86_400 + 9 * 3600 + 5 * 60 + 59),
            ..Data::default()
        };
        let html = render(&data);
        assert!(html.contains("29 фев 2024, 09:05 UTC"));
        assert!(html.contains("повторные скачивания"));
        assert!(!html.contains("GitHub не ответил"));
        data.downloads_at = Some(-1);
        assert!(render(&data).contains("31 дек 1969, 23:59 UTC"));
        data.downloads_at = None;
        assert!(!render(&data).contains("Данные на"));
    }

    #[test]
    fn stale_snapshot_keeps_totals_and_is_distinct_from_unavailable() {
        let mut data = Data {
            releases: Some(vec![Release {
                exe: 21,
                zip: 6,
                ..Release::default()
            }]),
            downloads_at: Some(86_400),
            downloads_stale: true,
            ..Data::default()
        };
        let html = render(&data);
        assert!(html.contains("GitHub не ответил"));
        assert!(html.contains("2 янв 1970, 00:00 UTC"));
        assert!(html.contains(">27</strong>"));
        data.releases = None;
        let unavailable = render(&data);
        assert!(!unavailable.contains("GitHub не ответил"));
        assert!(!unavailable.contains("2 янв 1970, 00:00 UTC"));
        assert!(unavailable.contains("Не удалось получить данные GitHub"));
    }

    #[test]
    fn large_counts_and_rounding() {
        assert_eq!(average(11, 4), "2,8");
        assert_eq!(average(10, 3), "3,3");
        assert_eq!(number(1_234_567_u64), "1\u{202f}234\u{202f}567");
        let day = Day {
            reporting: u64::MAX,
            active: 3,
            launches: u64::MAX,
            ..Day::default()
        };
        let releases = Some(vec![Release {
            exe: u64::MAX,
            zip: u64::MAX,
            ..Release::default()
        }]);
        let html = render(&Data {
            days: 90,
            daily: vec![day],
            releases,
            ..Data::default()
        });
        assert!(html.contains(&number(2 * u128::from(u64::MAX))));
        assert!(!html.contains("NaN"));
    }
}
