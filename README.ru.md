# SVG2GCode 1.0.4 — SVG → G-code для плоттера с ручкой

Локальное десктопное приложение (**Windows и Linux**, **GUI + CLI**) для преобразования векторных файлов **SVG / SVGZ** в готовый **G-code** для перьевого плоттера (GRBL / Z-ось).

![Главное окно SVG2GCode](docs/screenshot.png)

English documentation: [README.md](README.md).

## Скачать

Готовые сборки доступны на странице [Releases](https://github.com/Teker325/SVG2GCode/releases/latest):

### Windows (x64)

- **`SVG2GCode-1.0.4-portable-win64.zip`** *(рекомендуется)* — распакуйте архив и запустите `SVG2GCode.exe` (папка `_internal` должна лежать рядом). Быстрый запуск, работает даже из папок только для чтения.
- **`SVG2GCode-1.0.4-win64.exe`** — один исполняемый файл (распаковывает библиотеки в `%TEMP%` при запуске и удаляет их при выходе).

### Linux (x86_64)

- **`SVG2GCode-1.0.4-linux-x64.tar.gz`** — портативный архив для Linux; распакуйте и запустите `./run-svg2gcode.sh` (или `./SVG2GCode`).
- **`SVG2GCode-1.0.4-x86_64.AppImage`** — однофайловый AppImage (`chmod +x SVG2GCode-1.0.4-x86_64.AppImage` и запуск).
- **`SVG2GCode-1.0.4-amd64.deb`** — пакет для Debian / Ubuntu (`sudo apt install ./SVG2GCode-1.0.4-amd64.deb`; после установки доступен в меню приложений как **SVG2GCode** и в терминале командой `svg2gcode`).

Python, .NET и Inkscape не требуются. Приложение работает полностью офлайн.

## Возможности

- **Полная поддержка SVG / SVGZ:**
  - `<path>` (`M/L/H/V/C/S/Q/T/A/Z`, абсолютные и относительные команды, сжатые флаги дуг `0120` / `01-10`, точки `M x y Z` с `stroke-linecap="round|square"`)
  - `<rect>` (в т.ч. со скруглением), `<circle>`, `<ellipse>`, `<line>`, `<polyline>`, `<polygon>`
  - Группы, вложенные `<svg>` и `transform` (`matrix`, `translate`, `scale`, `rotate`, `skewX`, `skewY`) с разбиением кривых с учётом локального масштаба
  - `<use>` / `<symbol viewBox>` (включая наследование из `<defs><g>`) и `<switch>`
  - Единицы измерения (`mm`, `cm`, `in`, `pt`, `pc`, `%`), цвета с альфой (`rgba()`, `hsla()`, `#RGBA`, `#RRGGBBAA`), аппроксимация градиентов `url(#...)`, белые вырезы поверх тёмных фигур, `fill-rule="nonzero"` / `evenodd`
  - CSS-селекторы в `<style>` (теги, `.class`, `#id`, составные и вложенные) с учётом специфичности и `!important`
  - Сжатый формат `.svgz` и защита XML от `<!ENTITY>`
- **Два режима векторизации:**
  - **Контур** — берёт векторные линии из SVG как есть, с опциональной **заливкой тёмных областей** тремя способами: **Штриховка зигзагом**, **Перекрёстная штриховка** и **Концентрическая («луковица»)** (настраиваются шаг, угол и отступ внутрь от контура, чтобы тонкие линии не затрагивались).
  - **Осевые линии** — растеризует чёрно-белую трассировку, строит скелет Чжан-Суэня до полной сходимости и сшивает граф в непрерывные штрихи.
- **Интерактивный предпросмотр с зумом и панорамированием:**
  - Чёткий векторный масштаб от **50 % до 2000 %** (кнопки `− / % / + / Вписать`, колесо мыши к курсору в Windows и Linux X11/Wayland, `Ctrl++` / `Ctrl+-` / `Ctrl+0`)
  - Перетаскивание мышью, двойной клик для сброса к 100 %
  - Статистика: габарит, число штрихов и вершин, длина линии и переездов, оценка времени
  - HiDPI-интерфейс (Per-Monitor v2 на Windows, Xft-масштабирование на Linux) с живым переключателем языка **RU / EN** (`--lang ru|en`, выбор сохраняется автоматически)
- **G-code и автопроверка:**
  - Пресеты поля (`203 × 282 мм`, `A4` книжная/альбомная или своё), масштаб без искажений, центрирование, поворот `0/90/180/270°`, упрощение RDP, фильтр мелких штрихов, жадная сортировка штрихов
  - Выгрузка в одной или сразу двух осях Y (`SVG: Y вниз` и `GRBL: Y вверх / _yflip.gcode`)
  - Автоматический возврат пера в начало координат (`G0 X0.000 Y0.000` при поднятом пере перед `M2`, настраивается флажком в интерфейсе и `--return-home` / `--no-return-home` в CLI)
  - Проверка структуры и границ каждого сохраняемого файла (`G21`, `G90`, чередование пера, конечные значения Z, отсутствие `-0.000`, `M2` в конце)
  - Автоматический сброс кэша при изменении открытого SVG на диске
  - Незаметная фоновая проверка новых релизов на GitHub (компактная плашка в строке состояния с возможностью закрыть; отключается через `SVG2GCODE_NO_UPDATE_CHECK=1`)

### Значения по умолчанию

| Параметр | Значение |
| --- | --- |
| Поле | 203 × 282 мм (рабочая область плоттера); есть пресеты A4 210×297 и 297×210 |
| Размер рисунка | 190 мм по длинной стороне (помещается при любой ориентации) |
| Подача XY / Z | 5000 / 8000 мм/мин |
| Перо | Z вниз 5.00, Z вверх 0.00, возврат в `X0 Y0` в конце |
| Упрощение | 0.10 мм (RDP), мин. штрих 0.4 мм |
| Растр осевых | 2200 px по длинной стороне |
| Ось Y | SVG (сверху вниз) + автоматически Y-flip-копия |

## CLI

```bash
# Linux (.deb / portable / AppImage)
svg2gcode --cli рисунок.svg --out result.gcode --height 250 \
  --page-w 203 --page-h 282 --preview preview.png --also-yflip
```

```powershell
# Windows (PowerShell)
.\SVG2GCode.exe --cli рисунок.svg --out result.gcode --height 250 `
  --page-w 203 --page-h 282 --preview preview.png --also-yflip
```

Ключи: `--mode contour|centerline`, `--fill none|hatch|cross|concentric`, `--fill-step`, `--fill-angle`, `--fill-inset`, `--size N --size-mode long|height|width`, `--height N`, `--width N`, `--rotation 0|90|180|270`, `--page-w`, `--page-h`, `--eps`, `--min-len`, `--raster`, `--feed-xy`, `--feed-z`, `--pen-down`, `--pen-up`, `--return-home` / `--no-return-home`, `--y-flip`, `--also-yflip`, `--preview preview.png`, `--log file.log`.

На Windows для синхронного ожидания завершения в PowerShell-скриптах используйте `Start-Process -Wait -PassThru`; на Linux бинарник выполняется синхронно.

## Запуск из исходников и сборка

Требования: **Python 3.12+** (с `tkinter` / `python3-tk`), `numpy`, `Pillow`.

```bash
pip install -r requirements.txt
python3 run.py        # или ./run.sh на Linux
```

Тесты:

```bash
python3 -m unittest discover -s tests -v
```

Сборка пакетов (нужен `pyinstaller`):

```powershell
# Windows (PowerShell)
pip install -r requirements-build.txt
.\build.ps1
```

```bash
# Linux (x86_64: portable .tar.gz, .deb и .AppImage)
pip install -r requirements-build.txt
chmod +x build-linux.sh
./build-linux.sh
```

## Лицензия

[MIT](LICENSE)
