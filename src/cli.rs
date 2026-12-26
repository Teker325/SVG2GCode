//! Разбор аргументов командной строки и пакетный режим `--cli`.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::core::{self, Config, Engine, PlotError};
use crate::VERSION;

#[derive(Clone, Debug)]
pub struct CliArgs {
    pub input: Option<String>,
    pub out: Option<String>,
    pub cli: bool,
    pub gui: bool,
    pub mode: String,
    pub fill: String,
    pub fill_step: f64,
    pub fill_angle: f64,
    pub fill_inset: f64,
    pub size: f64,
    pub size_mode: String,
    pub height: Option<f64>,
    pub width: Option<f64>,
    pub rotation: i32,
    pub page_w: f64,
    pub page_h: f64,
    pub eps: f64,
    pub min_len: f64,
    pub raster: usize,
    pub feed_xy: f64,
    pub feed_z: f64,
    pub pen_down: f64,
    pub pen_up: f64,
    pub return_home: bool,
    pub y_flip: bool,
    pub also_yflip: bool,
    pub preview: Option<String>,
    pub log: Option<String>,
    pub lang: Option<String>,
    pub show_help: bool,
    pub show_version: bool,
}

impl Default for CliArgs {
    fn default() -> Self {
        let d = Config::default();
        Self {
            input: None,
            out: None,
            cli: false,
            gui: false,
            mode: d.mode,
            fill: d.fill_mode,
            fill_step: d.fill_step_mm,
            fill_angle: d.fill_angle,
            fill_inset: d.fill_inset_mm,
            size: d.size_mm,
            size_mode: d.size_mode,
            height: None,
            width: None,
            rotation: d.rotation,
            page_w: d.page_w,
            page_h: d.page_h,
            eps: d.eps_mm,
            min_len: d.min_len_mm,
            raster: d.raster_px,
            feed_xy: d.feed_xy,
            feed_z: d.feed_z,
            pen_down: d.pen_down,
            pen_up: d.pen_up,
            return_home: d.return_home,
            y_flip: false,
            also_yflip: false,
            preview: None,
            log: None,
            lang: None,
            show_help: false,
            show_version: false,
        }
    }
}

pub fn help_text() -> String {
    format!(
        "SVG2GCode {VERSION} — Преобразование SVG/SVGZ в G-code для плоттера с ручкой

Использование:
  SVG2GCode [ФАЙЛ.svg] [--gui] [--lang ru|en]
  SVG2GCode --cli ФАЙЛ.svg --out ФАЙЛ.gcode [ОПЦИИ]

Основные ключи:
  --cli                           Запустить в пакетном режиме без GUI
  --gui                           Открыть графический интерфейс
  --out <ФАЙЛ.gcode>              Выходной файл G-code
  --mode <contour|centerline>     Режим: contour (контур) | centerline (осевые линии)
  --fill <none|hatch|cross|concentric>
                                  Заливка тёмных областей в режиме contour
  --fill-step <ММ>                Шаг линий/колец заливки (по умолчанию 0.45)
  --fill-angle <ГРАД>             Угол штриховки (по умолчанию 45)
  --fill-inset <ММ>               Отступ заливки внутрь от контура (по умолчанию 0.20)
  --size <ММ>                     Целевой размер рисунка (по умолчанию 190)
  --size-mode <long|height|width> Сторона для --size (по умолчанию long)
  --height <ММ>                   То же, что --size <ММ> --size-mode height
  --width <ММ>                    То же, что --size <ММ> --size-mode width
  --rotation <0|90|180|270>       Поворот по часовой стрелке
  --page-w <ММ>                   Ширина рабочего поля (по умолчанию 203)
  --page-h <ММ>                   Высота рабочего поля (по умолчанию 282)
  --eps <ММ>                      Упрощение RDP, мм (по умолчанию 0.10)
  --min-len <ММ>                  Минимальная длина штриха, мм (по умолчанию 0.4)
  --raster <PX>                   Растр осевых линий, px (по умолчанию 2200)
  --feed-xy <ММ/МИН>              Подача XY (по умолчанию 5000)
  --feed-z <ММ/МИН>               Подача Z (по умолчанию 8000)
  --pen-down <Z>                  Z опущенного пера (по умолчанию 5)
  --pen-up <Z>                    Z поднятого пера (по умолчанию 0)
  --return-home / --no-return-home
                                  Возврат пера в X0 Y0 в конце (по умолчанию вкл.)
  --y-flip                        Начало координат снизу слева (GRBL, Y вверх)
  --also-yflip                    Сохранить копию со второй осью Y
  --preview <ФАЙЛ.png>            Сохранить PNG-предпросмотр
  --log <ФАЙЛ.log>                Записать журнал выполнения в файл
  --lang <ru|en>                  Язык интерфейса GUI
  -V, --version                   Показать версию
  -h, --help                      Показать эту справку"
    )
}

pub fn parse_args<I, S>(iter: I) -> Result<CliArgs, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let raw: Vec<String> = iter.into_iter().map(|s| s.as_ref().to_string()).collect();
    let mut args = CliArgs::default();
    let mut i = 0usize;

    let need_val = |idx: usize, flag: &str, list: &[String]| -> Result<String, String> {
        list.get(idx + 1)
            .cloned()
            .ok_or_else(|| format!("Ключ {flag} требует значения."))
    };
    let parse_f64 = |val: &str, flag: &str| -> Result<f64, String> {
        val.parse::<f64>()
            .map_err(|_| format!("Ключ {flag}: ожидалось число, получено '{val}'."))
    };

    while i < raw.len() {
        let tok = raw[i].as_str();
        // Поддержка формы --flag=value
        if let Some((k, v)) = tok.split_once('=') {
            if k.starts_with("--") {
                let mut expanded = vec![k.to_string(), v.to_string()];
                expanded.extend_from_slice(&raw[i + 1..]);
                let mut prefix = raw[..i].to_vec();
                prefix.extend(expanded);
                return parse_args(prefix);
            }
        }

        match tok {
            "-h" | "--help" => args.show_help = true,
            "-V" | "--version" => args.show_version = true,
            "--cli" => args.cli = true,
            "--gui" => args.gui = true,
            "--return-home" => args.return_home = true,
            "--no-return-home" => args.return_home = false,
            "--y-flip" => args.y_flip = true,
            "--also-yflip" => args.also_yflip = true,
            "--out" => {
                args.out = Some(need_val(i, tok, &raw)?);
                i += 1;
            }
            "--mode" => {
                let v = need_val(i, tok, &raw)?;
                if !matches!(v.as_str(), "contour" | "centerline") {
                    return Err(format!("Недопустимый --mode '{v}' (ожидалось contour или centerline)."));
                }
                args.mode = v;
                i += 1;
            }
            "--fill" => {
                let v = need_val(i, tok, &raw)?;
                if !matches!(v.as_str(), "none" | "hatch" | "cross" | "concentric") {
                    return Err(format!(
                        "Недопустимый --fill '{v}' (ожидалось none, hatch, cross или concentric)."
                    ));
                }
                args.fill = v;
                i += 1;
            }
            "--fill-step" => {
                let v = need_val(i, tok, &raw)?;
                args.fill_step = parse_f64(&v, tok)?;
                i += 1;
            }
            "--fill-angle" => {
                let v = need_val(i, tok, &raw)?;
                args.fill_angle = parse_f64(&v, tok)?;
                i += 1;
            }
            "--fill-inset" => {
                let v = need_val(i, tok, &raw)?;
                args.fill_inset = parse_f64(&v, tok)?;
                i += 1;
            }
            "--size" => {
                let v = need_val(i, tok, &raw)?;
                args.size = parse_f64(&v, tok)?;
                i += 1;
            }
            "--size-mode" => {
                let v = need_val(i, tok, &raw)?;
                if !matches!(v.as_str(), "long" | "height" | "width") {
                    return Err(format!(
                        "Недопустимый --size-mode '{v}' (ожидалось long, height или width)."
                    ));
                }
                args.size_mode = v;
                i += 1;
            }
            "--height" => {
                let v = need_val(i, tok, &raw)?;
                args.height = Some(parse_f64(&v, tok)?);
                i += 1;
            }
            "--width" => {
                let v = need_val(i, tok, &raw)?;
                args.width = Some(parse_f64(&v, tok)?);
                i += 1;
            }
            "--rotation" => {
                let v = need_val(i, tok, &raw)?;
                let r: i32 = v
                    .parse()
                    .map_err(|_| format!("Ключ --rotation: ожидалось целое число, получено '{v}'."))?;
                if !matches!(r, 0 | 90 | 180 | 270) {
                    return Err(format!("Ключ --rotation: ожидалось 0, 90, 180 или 270, получено {r}."));
                }
                args.rotation = r;
                i += 1;
            }
            "--page-w" => {
                let v = need_val(i, tok, &raw)?;
                args.page_w = parse_f64(&v, tok)?;
                i += 1;
            }
            "--page-h" => {
                let v = need_val(i, tok, &raw)?;
                args.page_h = parse_f64(&v, tok)?;
                i += 1;
            }
            "--eps" => {
                let v = need_val(i, tok, &raw)?;
                args.eps = parse_f64(&v, tok)?;
                i += 1;
            }
            "--min-len" => {
                let v = need_val(i, tok, &raw)?;
                args.min_len = parse_f64(&v, tok)?;
                i += 1;
            }
            "--raster" => {
                let v = need_val(i, tok, &raw)?;
                args.raster = v
                    .parse::<usize>()
                    .map_err(|_| format!("Ключ --raster: ожидалось целое число, получено '{v}'."))?;
                i += 1;
            }
            "--feed-xy" => {
                let v = need_val(i, tok, &raw)?;
                args.feed_xy = parse_f64(&v, tok)?;
                i += 1;
            }
            "--feed-z" => {
                let v = need_val(i, tok, &raw)?;
                args.feed_z = parse_f64(&v, tok)?;
                i += 1;
            }
            "--pen-down" => {
                let v = need_val(i, tok, &raw)?;
                args.pen_down = parse_f64(&v, tok)?;
                i += 1;
            }
            "--pen-up" => {
                let v = need_val(i, tok, &raw)?;
                args.pen_up = parse_f64(&v, tok)?;
                i += 1;
            }
            "--preview" => {
                args.preview = Some(need_val(i, tok, &raw)?);
                i += 1;
            }
            "--log" => {
                args.log = Some(need_val(i, tok, &raw)?);
                i += 1;
            }
            "--lang" => {
                let v = need_val(i, tok, &raw)?.to_ascii_lowercase();
                if !matches!(v.as_str(), "ru" | "en") {
                    return Err(format!("Ключ --lang: ожидалось ru или en, получено '{v}'."));
                }
                args.lang = Some(v);
                i += 1;
            }
            _ if tok.starts_with('-') => {
                return Err(format!("Неизвестный аргумент: {tok}"));
            }
            _ => {
                if args.input.is_none() {
                    args.input = Some(tok.to_string());
                } else {
                    return Err(format!("Лишний позиционный аргумент: {tok}"));
                }
            }
        }
        i += 1;
    }
    Ok(args)
}

pub fn args_to_cfg(args: &CliArgs) -> Result<Config, PlotError> {
    if args.height.is_some() && args.width.is_some() {
        return Err(PlotError(
            "Нельзя одновременно указывать --height и --width.".into(),
        ));
    }
    let (size_mode, size) = if let Some(h) = args.height {
        ("height".to_string(), h)
    } else if let Some(w) = args.width {
        ("width".to_string(), w)
    } else {
        (args.size_mode.clone(), args.size)
    };

    Ok(Config {
        mode: args.mode.clone(),
        size_mm: size,
        size_mode,
        rotation: args.rotation,
        page_w: args.page_w,
        page_h: args.page_h,
        eps_mm: args.eps,
        min_len_mm: args.min_len,
        raster_px: args.raster,
        feed_xy: args.feed_xy,
        feed_z: args.feed_z,
        pen_down: args.pen_down,
        pen_up: args.pen_up,
        return_home: args.return_home,
        fill_mode: args.fill.clone(),
        fill_step_mm: args.fill_step,
        fill_angle: args.fill_angle,
        fill_inset_mm: args.fill_inset,
    })
}

pub fn log_msg(msg: &str, log_path: Option<&str>) {
    if let Some(lp) = log_path {
        if let Ok(mut fh) = OpenOptions::new().create(true).append(true).open(lp) {
            let _ = writeln!(fh, "{msg}");
        }
    }
    println!("{msg}");
}

fn split_base_ext(path: &Path) -> (PathBuf, String) {
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    (parent.join(stem), ext)
}

pub fn run_cli(args: &CliArgs) -> i32 {
    let log = |m: &str| log_msg(m, args.log.as_deref());
    let (Some(ref input), Some(ref out_raw)) = (&args.input, &args.out) else {
        log("Для CLI нужны входной SVG и --out файл.gcode.");
        return 2;
    };

    let run = || -> Result<(), (i32, String)> {
        let cfg = args_to_cfg(args).map_err(|e| (2, e.0))?;
        cfg.validate().map_err(|e| (2, e.0))?;

        let mut engine = Engine::new();
        engine.open(input, true).map_err(|e| (1, e.0))?;
        let plan = engine.compute(&cfg).map_err(|e| (1, e.0))?;

        let out_p = PathBuf::from(out_raw);
        let (base, mut ext) = split_base_ext(&out_p);
        let final_out = if ext.is_empty() {
            ext = ".gcode".into();
            PathBuf::from(format!("{}{}", base.display(), ext))
        } else {
            out_p
        };

        if let Some(parent) = final_out.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| (1, format!("Не удалось создать папку вывода: {e}")))?;
            }
        }

        let text = plan.gcode(args.y_flip);
        let probs = core::check_gcode(&text, &cfg);
        if !probs.is_empty() {
            return Err((1, format!("Ошибка проверки G-code: {}", probs.join("; "))));
        }

        let mut alt_pair: Option<(PathBuf, String)> = None;
        if args.also_yflip {
            let alt_flip = !args.y_flip;
            let suffix = if alt_flip { "_yflip" } else { "_ytop" };
            let alt_path = PathBuf::from(format!("{}{}{}", base.display(), suffix, ext));
            let alt_text = plan.gcode(alt_flip);
            let alt_probs = core::check_gcode(&alt_text, &cfg);
            if !alt_probs.is_empty() {
                return Err((
                    1,
                    format!(
                        "Ошибка проверки G-code (копия оси Y): {}",
                        alt_probs.join("; ")
                    ),
                ));
            }
            alt_pair = Some((alt_path, alt_text));
        }

        fs::write(&final_out, text.as_bytes())
            .map_err(|e| (1, format!("Ошибка записи {}: {e}", final_out.display())))?;
        let mut written = vec![final_out];

        if let Some((alt_path, alt_text)) = alt_pair {
            fs::write(&alt_path, alt_text.as_bytes())
                .map_err(|e| (1, format!("Ошибка записи {}: {e}", alt_path.display())))?;
            written.push(alt_path);
        }

        if let Some(ref prev_raw) = args.preview {
            let prev_path = PathBuf::from(prev_raw);
            if let Some(parent) = prev_path.parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = fs::create_dir_all(parent);
                }
            }
            let im = core::render_preview(&plan.paths, &cfg, 900, 1200, 0.45);
            im.save_png(&prev_path).map_err(|e| (1, e))?;
        }

        for w in &plan.warnings {
            log(&format!("Предупреждение: {w}"));
        }
        let st = &plan.stats;
        log(&format!(
            "Готово: {:.1}×{:.1} мм, штрихов {}, вершин {}, линия {:.2} м, переезды {:.2} м.",
            st.width_mm,
            st.height_mm,
            st.strokes,
            st.vertices,
            st.ink_mm / 1000.0,
            st.travel_mm / 1000.0
        ));
        for p in written {
            log(&format!("Файл: {}", p.display()));
        }
        Ok(())
    };

    match run() {
        Ok(()) => 0,
        Err((code, msg)) => {
            log(&format!("Ошибка: {msg}"));
            code
        }
    }
}
