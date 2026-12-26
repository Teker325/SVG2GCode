//! Библиотека SVG2GCode: парсинг SVG/SVGZ, геометрия, скелет Чжан-Суэня,
//! заливка тёмных областей, генерация/проверка G-code, CLI и GUI (egui/eframe).

pub mod cli;
pub mod core;
pub mod fill;
pub mod geometry;
pub mod gui;
pub mod i18n;
pub mod pathparse;
pub mod skeleton;
pub mod skelvec;
pub mod updater;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
