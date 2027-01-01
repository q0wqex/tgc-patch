//! Zero-dependency cross-platform retro TUI front-end.
//! - Windows (7–11, 32/64-bit): universal 16-color `WriteConsoleOutputW` + `ReadConsoleInputW`
//!   (no VT100/ANSI dependency, works identically on legacy conhost and Windows Terminal).
//! - macOS / Unix: `termios` + ANSI (256-color / truecolor diff) + SGR mouse.
//! Patch logic stays in CLI mode: every action re-launches this executable with
//! matching flags and streams stdout/stderr into the live log area.

use std::io::{self, BufRead, BufReader, Read};
#[cfg(unix)]
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

// ============================================================================
// Palette
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rgb(u8, u8, u8);

const BG_WINDOW: Rgb = Rgb(29, 29, 28);
const BG_PANEL: Rgb = Rgb(35, 35, 33);
const BG_LOG: Rgb = Rgb(20, 20, 19);
const BG_BTN_SEC: Rgb = Rgb(44, 44, 41);
const BG_BTN_SEC_FOCUS: Rgb = Rgb(62, 60, 55);
const BG_OPT_FOCUS: Rgb = Rgb(48, 45, 39);
const BG_TAB_ACTIVE: Rgb = Rgb(68, 56, 38);

const BORDER_SUBTLE: Rgb = Rgb(68, 68, 64);
const BORDER_BTN_SEC: Rgb = Rgb(96, 95, 90);

const TEXT_PRIMARY: Rgb = Rgb(225, 223, 216);
const TEXT_MUTED: Rgb = Rgb(148, 146, 140);
const TEXT_DIM: Rgb = Rgb(112, 110, 104);

const STATUS_OK: Rgb = Rgb(127, 184, 110);
const STATUS_ERR: Rgb = Rgb(214, 108, 94);
const STATUS_WARN: Rgb = Rgb(216, 168, 78);

const AMBER_FILL: Rgb = Rgb(220, 125, 22);
const AMBER_FOCUS: Rgb = Rgb(240, 150, 44);
const AMBER_DISABLED: Rgb = Rgb(92, 68, 40);
const AMBER_TEXT: Rgb = Rgb(22, 18, 14);

// ============================================================================
// Tabs & Options Catalog
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Main,
    Perf,
    Misc,
    Notifs,
    System,
    Dev,
}

const ALL_TABS: [Tab; 6] = [
    Tab::Main,
    Tab::Perf,
    Tab::Misc,
    Tab::Notifs,
    Tab::System,
    Tab::Dev,
];

impl Tab {
    fn index(self) -> usize {
        match self {
            Tab::Main => 0,
            Tab::Perf => 1,
            Tab::Misc => 2,
            Tab::Notifs => 3,
            Tab::System => 4,
            Tab::Dev => 5,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tab::Main => "Осн.",
            Tab::Perf => "Произв.",
            Tab::Misc => "Разное",
            Tab::Notifs => "Увед.",
            Tab::System => "Сист.",
            Tab::Dev => "Dev",
        }
    }
}

struct OptSpec {
    tab: Tab,
    title: &'static str,
    desc: &'static str,
    default_on: bool,
    recommended: bool,
    windows_only: bool,
    /// CLI flag emitted when turned OFF (for `default_on: true`).
    flag_when_off: &'static str,
    /// CLI flag emitted when turned ON (for `default_on: false` non-notif options).
    flag_when_on: &'static str,
    /// Notification category id when `tab == Tab::Notifs` (bundled into `--mute-notifs=...`).
    notif_cat: &'static str,
}

impl OptSpec {
    const fn is_supported(&self) -> bool {
        !(self.windows_only && cfg!(target_os = "macos"))
    }
}

const OPTS: [OptSpec; 59] = [
    // --- Tab 1: Основное (patcher-level) ---
    OptSpec {
        tab: Tab::Main,
        title: "Облегчить клиент (Slim)",
        desc: "Вырезает лишние dev-пакеты и старые скрипты из app.asar (~207 → ~38 МБ). Ускоряет запуск игры.",
        default_on: true,
        recommended: true,
        windows_only: false,
        flag_when_off: "--no-slim",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Main,
        title: "Фикс друзей VK",
        desc: "Чинит загрузку друзей и соседей из VK: один раз запросит доп. вход, основной вход не трогает.",
        default_on: true,
        recommended: true,
        windows_only: false,
        flag_when_off: "--no-vk-friends-token",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Main,
        title: "Масштаб 1:1 (высокий DPI)",
        desc: "Повышает FPS при масштабе Windows 125–200%. Отключите, если интерфейс на 4K кажется мелким.",
        default_on: true,
        recommended: true,
        windows_only: true,
        flag_when_off: "--no-dpi",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Main,
        title: "Без фоновых проверок (6 мин)",
        desc: "Отключает опрос обновлений каждые 6 минут. Проверка при запуске остаётся — обновления приходят.",
        default_on: true,
        recommended: true,
        windows_only: false,
        flag_when_off: "--no-quiet-updater",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Main,
        title: "Закрывать игру перед патчем",
        desc: "Если Tortuga Game Club запущен, патчер сам аккуратно закроет его, чтобы app.asar не был заблокирован.",
        default_on: true,
        recommended: true,
        windows_only: false,
        flag_when_off: "--no-close-tgc",
        flag_when_on: "",
        notif_cat: "",
    },
    // --- Tab 2: Производительность ---
    OptSpec {
        tab: Tab::Perf,
        title: "Лёгкие дроны (VipDrone)",
        desc: "Упрощает VipDrone.swf (~4 → ~0.6 МБ): убирает blendMode=layer, замораживает циклы и включает cacheAsBitmap.",
        default_on: true,
        recommended: true,
        windows_only: false,
        flag_when_off: "--no-lite-drones",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Perf,
        title: "Фикс утечек и памяти SWF",
        desc: "Чинит утечки setTimeout и форк-бомбы в SWF, чистит сцену /swf/ и ограничивает кэш скелетов (100 → 6).",
        default_on: true,
        recommended: true,
        windows_only: false,
        flag_when_off: "--no-fix-swf-timers",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Perf,
        title: "HTTP/2 для загрузки",
        desc: "Загружает ресурсы комнат и одежды по HTTP/2 в одном соединении (с автооткатом на HTTP/1.1).",
        default_on: true,
        recommended: true,
        windows_only: false,
        flag_when_off: "--no-http2",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Perf,
        title: "Приоритет Flash и GPU",
        desc: "Повышает приоритет процессов Flash (High) и GPU (AboveNormal). Удерживает игру на быстрых ядрах.",
        default_on: true,
        recommended: true,
        windows_only: true,
        flag_when_off: "--no-auto-priority",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Тюнинг GC Flash",
        desc: "GCOption в mms.cfg: -load, -loadCeiling, -gcwork. Выкл. — стандартный GC Flash.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--no-gc-tuning",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Безлимитные кеши AVM2",
        desc: "CacheSizeBindings=0 и CacheSizeMetadata=0: кеши метаданных классов без лимита. Выкл. — дефолты Flash (32 и 1).",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-mms-drop=CacheSizeBindings,CacheSizeMetadata",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Встроенный AssetCache Flash выключен",
        desc: "AssetCacheSize=0: отключает AssetCache Flash (кеш SWF делает наш SwfFastCache). Выкл. — кеш Flash включён.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-mms-drop=AssetCacheSize",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Ранний JIT OSR",
        desc: "AS3OSR=4: on-stack-replacement включается раньше на горячих циклах интерфейса.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-mms-drop=AS3OSR",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "JIT без hardening",
        desc: "AS3Hardening=0: убирает constant-blinding в JIT (быстрее). Выкл. — защита включена.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-mms-drop=AS3Hardening",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Полный FPS в фоне",
        desc: "FullFramerateWhenInvisible=1: ENTER_FRAME и сокеты живут при Alt-Tab/сворачивании. Выкл. — Flash тормозит в фоне.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-mms-drop=FullFramerateWhenInvisible",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Таймаут скрипта 60 с",
        desc: "ScriptStuckTimeout=60: нет ошибки #1502 на тяжёлых комнатах. Выкл. — 15 с по умолчанию.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-mms-drop=ScriptStuckTimeout",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Без jitter таймеров и событий",
        desc: "TimerJitter/EventJitter=0: убирает 100 мкс джиттера (защита от Spectre). Выкл. — джиттер включён.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-mms-drop=TimerJitterMicroseconds,EventJitterMicroseconds",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Автообновление Flash выключено",
        desc: "AutoUpdateDisable=1: Flash не проверяет обновления. Выкл. — проверка включена.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-mms-drop=AutoUpdateDisable",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Файл mms.cfg (настройки Flash)",
        desc: "Патч пишет mms.cfg. Выкл. — файл не трогается совсем, все mms-пункты выше не действуют.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=mms",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "GPU высокой производительности (Windows)",
        desc: "Ставит в реестре предпочтение дискретной видеокарты для игры.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=gpu-pref",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Флаги GPU/Chromium в main.js",
        desc: "Весь блок Chromium-флагов (breakpad, logging, GPU-растеризация, zero-copy, occlusion, масштаб 1:1). Выкл. — блок не добавляется.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=gpu-switches",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Без краш-репортов и логов Chromium",
        desc: "disable-breakpad и disable-logging: меньше диска и CPU.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=breakpad-logging",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "GPU-растеризация и zero-copy",
        desc: "ignore-gpu-blacklist, gpu-rasterization, oop-rasterization, zero-copy.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=gpu-raster",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Отключён occlusion окна",
        desc: "CalculateNativeWinOcclusion выключен: Windows не считает окно закрытым и не сбрасывает кадры.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=gpu-occlusion",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Кеш-движок v2 (SSD)",
        desc: "Подмена reimplementProtocols(): кеш SWF/ZIP/аватаров на диске, HTTP/2, приоритет, дроны, фикс таймеров, VK-токен. Выкл. — всё это не работает.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=cache-v2",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Патч IPC: окно игры и лаунчер",
        desc: "Окно игры без throttling, скрытие лаунчера, глушение FCM и логов IPC.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=ipc",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Патч updateHandler",
        desc: "Отключает опрос обновлений раз в 6 минут.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=updater-js",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Патч BigBrother",
        desc: "Отключает мёртвую телеметрию на 192.168.3.21.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=bigbrother",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Патч HttpService",
        desc: "Buffer.concat за O(N) и обработка ошибок ответа.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=http-service",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Патч Logger",
        desc: "Скрывает живые токены в system.log.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=logger",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Правка index.html",
        desc: "Вырезает nomodule/ES5-скрипты из dist/index.html.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=index-html",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Заглушен TGC.log",
        desc: "Flash не пишет console.log в рендерер на каждый вызов TGC.log().",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=renderer-log",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Локальный профиль игрока",
        desc: "Свой профиль берётся локально без VK users.get при старте.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=renderer-selfprofile",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Dev,
        title: "Кеш списка друзей (2 мин)",
        desc: "Список друзей кешируется на 2 минуты.",
        default_on: true,
        recommended: false,
        windows_only: false,
        flag_when_off: "--dev-skip=renderer-friends",
        flag_when_on: "",
        notif_cat: "",
    },
    // --- Tab 3: Разное ---
    OptSpec {
        tab: Tab::Misc,
        title: "Скрывать лаунчер в игре",
        desc: "Прячет окно лаунчера во время игры, убирая анимацию баннеров и лишнюю нагрузку. При выходе вернётся.",
        default_on: true,
        recommended: true,
        windows_only: false,
        flag_when_off: "--no-hide-launcher",
        flag_when_on: "",
        notif_cat: "",
    },
    OptSpec {
        tab: Tab::Misc,
        title: "Ввод цифр при передаче",
        desc: "Делает поле количества при передаче ресурсов редактируемым: можно печатать число с клавиатуры.",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "--editable-transfer",
        notif_cat: "",
    },
    // --- Tab 4: Уведомления (22 категории, по умолчанию все показываются) ---
    OptSpec {
        tab: Tab::Notifs,
        title: "Вход друзей",
        desc: "Скрывает уведомления, когда друг заходит в игру.",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "login",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Запрос отправлен",
        desc: "Скрывает «получит твой запрос через мгновение» (обмен, поцелуй, объятия, клан, игры…).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "request_sent",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Ответы на приглашения",
        desc: "Скрывает уведомления о принятии или отклонении приглашения.",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "invite_result",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Помощь другу (запрос)",
        desc: "Скрывает подтверждение после отправки запроса помощи другу.",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "friend_help",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Подарки (отпр. / забрать)",
        desc: "Скрывает уведомления «подарок отправлен» и «забери подарок».",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "gifts",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Покупки в магазине",
        desc: "Скрывает уведомления после покупки товаров и спецпредложений.",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "shop",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Колесо фортуны (джекпот)",
        desc: "Скрывает уведомления о том, что кто-то выиграл джекпот (с кнопкой игры).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "fortune_jackpot",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Создание событий (город/клан)",
        desc: "Скрывает уведомления о новых событиях в городе и клане (с кнопкой перехода).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "events_created",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "VIP и дроны",
        desc: "Скрывает уведомления о покупке/подарке VIP, новом уровне VIP и новом дроне (с кнопками).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "vip",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Клан (заявки / уведомления)",
        desc: "Скрывает клановые уведомления и всплывающие панели клана (с кнопками).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "clan",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Отношения, достижения, рейтинги",
        desc: "Скрывает уведомления о новых отношениях, достижениях, репутации и топах (с кнопками).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "social_status",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Входящие подарки, письма, переводы",
        desc: "Скрывает входящие подарки, открытки, бутылки, письма, запросы и переводы предметов (с кнопками).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "mail_gifts",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Работы, локации, мини-игры",
        desc: "Скрывает приглашения на работу, каток, горнолыжку, мини-игры, кафе и 3D-принтер (с кнопками).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "activities",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Розыгрыши, торты, краски, чары",
        desc: "Скрывает уведомления о тортах, красках, мороженом, розыгрышах и чарах (с кнопками).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "fun_pranks",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Снежки (с ответом)",
        desc: "Скрывает уведомления «в тебя попали снежком» с кнопкой ответа.",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "snowballs",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Питомцы",
        desc: "Скрывает уведомления о новом, удалённом, путешествующем питомце и просьбах помощи.",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "pets",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Аренда (каток, сноуборд)",
        desc: "Скрывает уведомления об аренде инвентаря на катке, хоккее и сноуборде.",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "rent",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Мастерская",
        desc: "Скрывает баннеры «готово / собрать» и «просьба отправлена» (мастерская работает).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "craft",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Салюты",
        desc: "Скрывает уведомления о взрывах фейерверков и массовых запусках.",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "fireworks",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Сезонные ивенты",
        desc: "Скрывает сезонные карточки ивентов (покупки, награды, секреты, угощения, панели).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "events_info",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Жалобы, тикеты и модерация",
        desc: "Скрывает подтверждения жалоб, тикетов, почты и действий модератора (бан/разбан).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "moderation",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Лимит запросов («Слишком часто»)",
        desc: "Скрывает всплывающее окно ошибки «Вы слишком часто отправляете…» (серверный лимит не меняет).",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "rate_limit",
    },
    OptSpec {
        tab: Tab::Notifs,
        title: "Прочее (реклама, трофеи)",
        desc: "Скрывает рекламу мобильного, внешность, чат-декор, ДР/бутылку, отмену свадьбы и трофеи FD.",
        default_on: false,
        recommended: false,
        windows_only: false,
        flag_when_off: "",
        flag_when_on: "",
        notif_cat: "misc",
    },
];

// ============================================================================
// Events & Platform Terminal Abstraction
// ============================================================================

enum Event {
    Up,
    Down,
    Left,
    Right,
    Tab,
    BackTab,
    Enter,
    Space,
    Backspace,
    Esc,
    PageUp,
    PageDown,
    Char(char),
    Click { col: u16, row: u16 },
    WheelUp,
    WheelDown,
    Resize,
    Quit,
}

#[cfg(windows)]
mod term {
    use super::{Event, Rgb};
    use std::io;
    use std::mem::zeroed;
    use std::time::Duration;

    const STD_INPUT_HANDLE: u32 = -10i32 as u32;
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const INVALID_HANDLE_VALUE: isize = -1;

    const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
    const ENABLE_LINE_INPUT: u32 = 0x0002;
    const ENABLE_ECHO_INPUT: u32 = 0x0004;
    const ENABLE_WINDOW_INPUT: u32 = 0x0008;
    const ENABLE_MOUSE_INPUT: u32 = 0x0010;
    const ENABLE_QUICK_EDIT_MODE: u32 = 0x0040;
    const ENABLE_EXTENDED_FLAGS: u32 = 0x0080;

    const KEY_EVENT: u16 = 0x0001;
    const MOUSE_EVENT: u16 = 0x0002;
    const WINDOW_BUFFER_SIZE_EVENT: u16 = 0x0004;

    const FROM_LEFT_1ST_BUTTON_PRESSED: u32 = 0x0001;
    const MOUSE_WHEELED: u32 = 0x0004;

    const LEFT_CTRL_PRESSED: u32 = 0x0008;
    const RIGHT_CTRL_PRESSED: u32 = 0x0004;
    const SHIFT_PRESSED: u32 = 0x0010;

    const WAIT_OBJECT_0: u32 = 0;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Coord {
        pub x: i16,
        pub y: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct SmallRect {
        pub left: i16,
        pub top: i16,
        pub right: i16,
        pub bottom: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CharInfo {
        pub unicode_char: u16,
        pub attributes: u16,
    }

    #[repr(C)]
    struct ConsoleScreenBufferInfo {
        size: Coord,
        cursor_pos: Coord,
        attrs: u16,
        window: SmallRect,
        max_window_size: Coord,
    }

    #[repr(C)]
    struct ConsoleCursorInfo {
        size: u32,
        visible: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KeyEventRecord {
        b_key_down: i32,
        repeat_count: u16,
        virtual_key_code: u16,
        virtual_scan_code: u16,
        unicode_char: u16,
        control_key_state: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MouseEventRecord {
        mouse_pos: Coord,
        button_state: u32,
        control_key_state: u32,
        event_flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WindowBufferSizeRecord {
        size: Coord,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    union EventUnion {
        key_event: KeyEventRecord,
        mouse_event: MouseEventRecord,
        window_buffer_size_event: WindowBufferSizeRecord,
        pad: [u32; 4],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct InputRecord {
        event_type: u16,
        _pad: u16,
        event: EventUnion,
    }

    extern "system" {
        fn GetStdHandle(which: u32) -> isize;
        fn GetConsoleMode(h: isize, mode: *mut u32) -> i32;
        fn SetConsoleMode(h: isize, mode: u32) -> i32;
        fn GetConsoleScreenBufferInfo(h: isize, info: *mut ConsoleScreenBufferInfo) -> i32;
        fn ReadConsoleInputW(h: isize, buf: *mut InputRecord, len: u32, read: *mut u32) -> i32;
        fn WriteConsoleOutputW(
            h: isize,
            buf: *const CharInfo,
            buf_size: Coord,
            buf_coord: Coord,
            write_region: *mut SmallRect,
        ) -> i32;
        fn GetConsoleCursorInfo(h: isize, info: *mut ConsoleCursorInfo) -> i32;
        fn SetConsoleCursorInfo(h: isize, info: *const ConsoleCursorInfo) -> i32;
        fn SetConsoleTitleW(title: *const u16) -> i32;
        fn WaitForSingleObject(h: isize, ms: u32) -> u32;
        fn GetConsoleOutputCP() -> u32;
        fn SetConsoleOutputCP(cp: u32) -> i32;
        fn GetConsoleCP() -> u32;
        fn SetConsoleCP(cp: u32) -> i32;
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        fn SetConsoleWindowInfo(h: isize, absolute: i32, rect: *const SmallRect) -> i32;
        fn SetConsoleScreenBufferSize(h: isize, size: Coord) -> i32;
        fn CreateConsoleScreenBuffer(
            access: u32,
            share: u32,
            sec: *const u8,
            flags: u32,
            data: *const u8,
        ) -> isize;
        fn SetConsoleActiveScreenBuffer(h: isize) -> i32;
        fn CloseHandle(h: isize) -> i32;
    }

    const GENERIC_READ_WRITE: u32 = 0xC000_0000;
    const FILE_SHARE_READ_WRITE: u32 = 0x0000_0003;
    const CONSOLE_TEXTMODE_BUFFER: u32 = 1;

    /// Best-effort resize only when we own the console (double-clicked exe).
    unsafe fn maybe_fit_console(hout: isize, target_cols: i16, target_rows: i16) {
        let mut pids = [0u32; 4];
        if GetConsoleProcessList(pids.as_mut_ptr(), 4) != 1 {
            return;
        }
        let mut info: ConsoleScreenBufferInfo = zeroed();
        if GetConsoleScreenBufferInfo(hout, &mut info) == 0 {
            return;
        }
        let cur_w = info.window.right - info.window.left + 1;
        let cur_h = info.window.bottom - info.window.top + 1;
        let w = target_cols.min(info.max_window_size.x).max(80);
        let h = target_rows.min(info.max_window_size.y).max(24);
        if cur_w == w && cur_h == h {
            return;
        }
        let new_rect = SmallRect {
            left: 0,
            top: 0,
            right: w - 1,
            bottom: h - 1,
        };
        let new_buf = Coord { x: w, y: h };
        if cur_w < w || cur_h < h {
            let _ = SetConsoleScreenBufferSize(hout, new_buf);
            let _ = SetConsoleWindowInfo(hout, 1, &new_rect);
        } else {
            let _ = SetConsoleWindowInfo(hout, 1, &new_rect);
            let _ = SetConsoleScreenBufferSize(hout, new_buf);
        }
    }

    pub fn is_available() -> bool {
        unsafe {
            let hin = GetStdHandle(STD_INPUT_HANDLE);
            let hout = GetStdHandle(STD_OUTPUT_HANDLE);
            if hin == 0
                || hin == INVALID_HANDLE_VALUE
                || hout == 0
                || hout == INVALID_HANDLE_VALUE
            {
                return false;
            }
            let (mut mi, mut mo) = (0u32, 0u32);
            GetConsoleMode(hin, &mut mi) != 0 && GetConsoleMode(hout, &mut mo) != 0
        }
    }

    /// Windows 16-color palette matching standard Win32 conhost attributes (0..=15).
    const WIN16: [Rgb; 16] = [
        Rgb(12, 12, 12),    // 0  black
        Rgb(0, 55, 218),    // 1  dark blue
        Rgb(19, 161, 14),   // 2  dark green
        Rgb(58, 150, 221),  // 3  dark cyan
        Rgb(197, 15, 31),   // 4  dark red
        Rgb(136, 23, 152),  // 5  dark magenta
        Rgb(193, 156, 0),   // 6  dark yellow / amber
        Rgb(204, 204, 204), // 7  gray
        Rgb(118, 118, 118), // 8  dark gray
        Rgb(59, 120, 255),  // 9  bright blue
        Rgb(22, 198, 12),   // 10 bright green
        Rgb(97, 214, 214),  // 11 bright cyan
        Rgb(231, 72, 86),   // 12 bright red
        Rgb(180, 0, 158),   // 13 bright magenta
        Rgb(249, 241, 165), // 14 bright yellow
        Rgb(242, 242, 242), // 15 bright white
    ];

    pub fn rgb_to_win16(c: Rgb) -> u16 {
        // Explicit crisp mapping for our UI palette so Win7–Win11 look clean and legible.
        if c == super::BG_LOG || c == super::BG_WINDOW || c == super::BG_PANEL {
            return 0; // black
        }
        if c == super::BG_BTN_SEC || c == super::BG_BTN_SEC_FOCUS || c == super::BG_OPT_FOCUS {
            return 8; // dark gray
        }
        if c == super::BG_TAB_ACTIVE || c == super::AMBER_FILL || c == super::AMBER_FOCUS {
            return 6; // amber / dark yellow
        }
        if c == super::AMBER_DISABLED {
            return 8; // dark gray
        }
        if c == super::AMBER_TEXT {
            return 0; // black text on amber button
        }
        if c == super::TEXT_PRIMARY {
            return 15; // bright white
        }
        if c == super::TEXT_MUTED || c == super::BORDER_BTN_SEC {
            return 7; // gray
        }
        if c == super::TEXT_DIM || c == super::BORDER_SUBTLE {
            return 8; // dark gray
        }
        if c == super::STATUS_OK {
            return 10; // bright green
        }
        if c == super::STATUS_ERR {
            return 12; // bright red
        }
        if c == super::STATUS_WARN {
            return 14; // bright yellow
        }
        let mut best = 0u16;
        let mut best_d = u32::MAX;
        for (i, p) in WIN16.iter().enumerate() {
            let dr = c.0 as i32 - p.0 as i32;
            let dg = c.1 as i32 - p.1 as i32;
            let db = c.2 as i32 - p.2 as i32;
            let d = (dr * dr + dg * dg + db * db) as u32;
            if d < best_d {
                best_d = d;
                best = i as u16;
            }
        }
        best
    }

    pub fn win_attr(fg: Rgb, bg: Rgb, bold: bool) -> u16 {
        let mut f = rgb_to_win16(fg);
        let b = rgb_to_win16(bg);
        if bold && f < 8 && b != f {
            // Brighten fg slightly when bold (e.g. dark yellow -> bright yellow on dark bg)
            if f == 6 && b == 0 {
                f = 14;
            } else if f == 7 {
                f = 15;
            }
        }
        if f == b {
            // Guarantee readability even if fg/bg collide on 16-color map.
            f = if b == 0 || b == 8 { 15 } else { 0 };
        }
        f | (b << 4)
    }

    pub struct Term {
        hin: isize,
        orig_hout: isize,
        alt_hout: isize,
        orig_in_mode: u32,
        orig_out_cp: u32,
        orig_in_cp: u32,
        orig_cursor: ConsoleCursorInfo,
        last_left_down: bool,
        last_size: (u16, u16),
        pending_surrogate: Option<u16>,
    }

    impl Term {
        pub fn enter() -> io::Result<Self> {
            unsafe {
                let hin = GetStdHandle(STD_INPUT_HANDLE);
                let orig_hout = GetStdHandle(STD_OUTPUT_HANDLE);
                if hin == 0
                    || hin == INVALID_HANDLE_VALUE
                    || orig_hout == 0
                    || orig_hout == INVALID_HANDLE_VALUE
                {
                    return Err(io::Error::new(
                        io::ErrorKind::Other,
                        "No console handles available",
                    ));
                }
                let mut orig_in_mode = 0u32;
                if GetConsoleMode(hin, &mut orig_in_mode) == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::Other,
                        "stdin is not a console",
                    ));
                }
                let orig_out_cp = GetConsoleOutputCP();
                let orig_in_cp = GetConsoleCP();
                let _ = SetConsoleOutputCP(65001);
                let _ = SetConsoleCP(65001);

                let alt_hout = CreateConsoleScreenBuffer(
                    GENERIC_READ_WRITE,
                    FILE_SHARE_READ_WRITE,
                    std::ptr::null(),
                    CONSOLE_TEXTMODE_BUFFER,
                    std::ptr::null(),
                );
                if alt_hout == 0 || alt_hout == INVALID_HANDLE_VALUE {
                    return Err(io::Error::new(
                        io::ErrorKind::Other,
                        "Failed to create alternate console buffer",
                    ));
                }
                let _ = SetConsoleActiveScreenBuffer(alt_hout);
                maybe_fit_console(alt_hout, 80, 24);

                let mut orig_cursor = ConsoleCursorInfo { size: 25, visible: 1 };
                let _ = GetConsoleCursorInfo(alt_hout, &mut orig_cursor);
                let hidden = ConsoleCursorInfo {
                    size: orig_cursor.size.max(1),
                    visible: 0,
                };
                let _ = SetConsoleCursorInfo(alt_hout, &hidden);

                let new_in = (orig_in_mode
                    & !(ENABLE_LINE_INPUT
                        | ENABLE_ECHO_INPUT
                        | ENABLE_PROCESSED_INPUT
                        | ENABLE_QUICK_EDIT_MODE))
                    | ENABLE_EXTENDED_FLAGS
                    | ENABLE_MOUSE_INPUT
                    | ENABLE_WINDOW_INPUT;
                let _ = SetConsoleMode(hin, new_in);

                let mut term = Self {
                    hin,
                    orig_hout,
                    alt_hout,
                    orig_in_mode,
                    orig_out_cp,
                    orig_in_cp,
                    orig_cursor,
                    last_left_down: false,
                    last_size: (80, 24),
                    pending_surrogate: None,
                };
                term.last_size = term.size();
                Ok(term)
            }
        }

        pub fn set_title(&self, title: &str) {
            let mut wide: Vec<u16> = title.encode_utf16().collect();
            wide.push(0);
            unsafe {
                let _ = SetConsoleTitleW(wide.as_ptr());
            }
        }

        pub fn size(&self) -> (u16, u16) {
            unsafe {
                let mut info: ConsoleScreenBufferInfo = zeroed();
                if GetConsoleScreenBufferInfo(self.alt_hout, &mut info) != 0 {
                    let cols = (info.window.right - info.window.left + 1).max(1) as u16;
                    let rows = (info.window.bottom - info.window.top + 1).max(1) as u16;
                    return (cols, rows);
                }
            }
            (80, 24)
        }

        pub fn write_cells(&self, cells: &[CharInfo], cols: u16, rows: u16) {
            if cols == 0 || rows == 0 {
                return;
            }
            unsafe {
                let mut rect = SmallRect {
                    left: 0,
                    top: 0,
                    right: (cols - 1) as i16,
                    bottom: (rows - 1) as i16,
                };
                let size = Coord {
                    x: cols as i16,
                    y: rows as i16,
                };
                let origin = Coord { x: 0, y: 0 };
                let _ = WriteConsoleOutputW(
                    self.alt_hout,
                    cells.as_ptr(),
                    size,
                    origin,
                    &mut rect,
                );
            }
        }

        fn window_origin(&self) -> (i16, i16) {
            unsafe {
                let mut info: ConsoleScreenBufferInfo = zeroed();
                if GetConsoleScreenBufferInfo(self.alt_hout, &mut info) != 0 {
                    return (info.window.left, info.window.top);
                }
            }
            (0, 0)
        }

        pub fn poll_event(&mut self, timeout: Duration) -> Option<Event> {
            let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
            unsafe {
                if WaitForSingleObject(self.hin, ms) != WAIT_OBJECT_0 {
                    return None;
                }
                let mut rec: InputRecord = zeroed();
                let mut read = 0u32;
                if ReadConsoleInputW(self.hin, &mut rec, 1, &mut read) == 0 || read == 0 {
                    return None;
                }
                match rec.event_type {
                    KEY_EVENT => {
                        let k = rec.event.key_event;
                        if k.b_key_down == 0 {
                            return None;
                        }
                        let ctrl = (k.control_key_state
                            & (LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED))
                            != 0;
                        let shift = (k.control_key_state & SHIFT_PRESSED) != 0;
                        if ctrl && (k.virtual_key_code == b'C' as u16 || k.unicode_char == 3) {
                            return Some(Event::Quit);
                        }
                        match k.virtual_key_code {
                            0x26 => Some(Event::Up),
                            0x28 => Some(Event::Down),
                            0x25 => Some(Event::Left),
                            0x27 => Some(Event::Right),
                            0x09 => {
                                if shift {
                                    Some(Event::BackTab)
                                } else {
                                    Some(Event::Tab)
                                }
                            }
                            0x0D => Some(Event::Enter),
                            0x08 => Some(Event::Backspace),
                            0x1B => Some(Event::Esc),
                            0x21 => Some(Event::PageUp),
                            0x22 => Some(Event::PageDown),
                            0x20 => Some(Event::Space),
                            _ => {
                                let u = k.unicode_char;
                                if u == 0 {
                                    return None;
                                }
                                if (0xD800..=0xDBFF).contains(&u) {
                                    self.pending_surrogate = Some(u);
                                    return None;
                                }
                                if let Some(hi) = self.pending_surrogate.take() {
                                    if (0xDC00..=0xDFFF).contains(&u) {
                                        let code = 0x10000
                                            + (((hi as u32 - 0xD800) << 10)
                                                | (u as u32 - 0xDC00));
                                        return char::from_u32(code).map(Event::Char);
                                    }
                                }
                                if u < 0x20 {
                                    None
                                } else {
                                    char::from_u32(u as u32).map(Event::Char)
                                }
                            }
                        }
                    }
                    MOUSE_EVENT => {
                        let m = rec.event.mouse_event;
                        if m.event_flags == MOUSE_WHEELED {
                            let delta = (m.button_state >> 16) as i16;
                            return if delta > 0 {
                                Some(Event::WheelUp)
                            } else if delta < 0 {
                                Some(Event::WheelDown)
                            } else {
                                None
                            };
                        }
                        if m.event_flags == 0 {
                            let down = (m.button_state & FROM_LEFT_1ST_BUTTON_PRESSED) != 0;
                            let pressed = down && !self.last_left_down;
                            self.last_left_down = down;
                            if pressed {
                                let (ox, oy) = self.window_origin();
                                let col = (m.mouse_pos.x - ox).max(0) as u16;
                                let row = (m.mouse_pos.y - oy).max(0) as u16;
                                return Some(Event::Click { col, row });
                            }
                        }
                        None
                    }
                    WINDOW_BUFFER_SIZE_EVENT => {
                        let cur = self.size();
                        if cur != self.last_size {
                            self.last_size = cur;
                            Some(Event::Resize)
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            }
        }
    }

    impl Drop for Term {
        fn drop(&mut self) {
            unsafe {
                let _ = SetConsoleCursorInfo(self.alt_hout, &self.orig_cursor);
                let _ = SetConsoleActiveScreenBuffer(self.orig_hout);
                let _ = CloseHandle(self.alt_hout);
                let _ = SetConsoleMode(self.hin, self.orig_in_mode);
                if self.orig_out_cp != 0 {
                    let _ = SetConsoleOutputCP(self.orig_out_cp);
                }
                if self.orig_in_cp != 0 {
                    let _ = SetConsoleCP(self.orig_in_cp);
                }
            }
        }
    }
}

#[cfg(unix)]
mod term {
    use super::Event;
    use std::io::{self, Write};
    use std::time::Duration;

    const STDIN_FD: i32 = 0;
    const STDOUT_FD: i32 = 1;
    const TCSANOW: i32 = 0;
    const POLLIN: i16 = 1;
    const TIOCGWINSZ: usize = 0x4008_7468;

    #[repr(C, align(8))]
    #[derive(Clone, Copy)]
    struct Termios([u8; 128]);

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }

    #[repr(C)]
    struct WinSize {
        ws_row: u16,
        ws_col: u16,
        ws_xpixel: u16,
        ws_ypixel: u16,
    }

    extern "C" {
        fn isatty(fd: i32) -> i32;
        fn tcgetattr(fd: i32, termios: *mut Termios) -> i32;
        fn tcsetattr(fd: i32, optional_actions: i32, termios: *const Termios) -> i32;
        fn cfmakeraw(termios: *mut Termios);
        fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
        fn read(fd: i32, buf: *mut u8, count: usize) -> isize;
        fn ioctl(fd: i32, request: usize, ...) -> i32;
    }

    pub fn is_available() -> bool {
        unsafe { isatty(STDIN_FD) != 0 && isatty(STDOUT_FD) != 0 }
    }

    pub fn supports_truecolor() -> bool {
        if let Ok(ct) = std::env::var("COLORTERM") {
            if ct.contains("truecolor") || ct.contains("24bit") {
                return true;
            }
        }
        if let Ok(tp) = std::env::var("TERM_PROGRAM") {
            if tp == "Apple_Terminal" {
                return false;
            }
            if matches!(
                tp.as_str(),
                "iTerm.app" | "vscode" | "WezTerm" | "Hyper" | "ghostty"
            ) {
                return true;
            }
        }
        false
    }

    pub struct Term {
        orig: Termios,
        last_size: (u16, u16),
    }

    impl Term {
        pub fn enter() -> io::Result<Self> {
            unsafe {
                if isatty(STDIN_FD) == 0 || isatty(STDOUT_FD) == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::Other,
                        "stdin/stdout is not a tty",
                    ));
                }
                let mut orig = Termios([0u8; 128]);
                if tcgetattr(STDIN_FD, &mut orig) != 0 {
                    return Err(io::Error::last_os_error());
                }
                let mut raw = orig;
                cfmakeraw(&mut raw);
                if tcsetattr(STDIN_FD, TCSANOW, &raw) != 0 {
                    return Err(io::Error::last_os_error());
                }
                let mut out = io::stdout();
                let _ = out.write_all(b"\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1006h\x1b[2J");
                let _ = out.flush();
                let s = Self::query_size();
                Ok(Self { orig, last_size: s })
            }
        }

        pub fn set_title(&self, title: &str) {
            let mut out = io::stdout();
            let _ = write!(out, "\x1b]0;{title}\x07");
            let _ = out.flush();
        }

        fn query_size() -> (u16, u16) {
            unsafe {
                let mut ws = WinSize {
                    ws_row: 0,
                    ws_col: 0,
                    ws_xpixel: 0,
                    ws_ypixel: 0,
                };
                if ioctl(STDOUT_FD, TIOCGWINSZ, &mut ws as *mut WinSize) == 0
                    && ws.ws_col > 0
                    && ws.ws_row > 0
                {
                    return (ws.ws_col, ws.ws_row);
                }
            }
            (80, 24)
        }

        pub fn size(&self) -> (u16, u16) {
            Self::query_size()
        }

        fn read_byte_timeout(timeout_ms: i32) -> Option<u8> {
            unsafe {
                let mut pfd = PollFd {
                    fd: STDIN_FD,
                    events: POLLIN,
                    revents: 0,
                };
                let r = poll(&mut pfd, 1, timeout_ms);
                if r <= 0 {
                    return None;
                }
                let mut b = 0u8;
                if read(STDIN_FD, &mut b, 1) == 1 {
                    Some(b)
                } else {
                    None
                }
            }
        }

        pub fn poll_event(&mut self, timeout: Duration) -> Option<Event> {
            let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
            let Some(b) = Self::read_byte_timeout(ms) else {
                let cur = Self::query_size();
                if cur != self.last_size {
                    self.last_size = cur;
                    return Some(Event::Resize);
                }
                return None;
            };
            match b {
                3 => Some(Event::Quit),
                b'\r' | b'\n' => Some(Event::Enter),
                b'\t' => Some(Event::Tab),
                b' ' => Some(Event::Space),
                0x7F | 0x08 => Some(Event::Backspace),
                0x1B => {
                    let Some(next) = Self::read_byte_timeout(25) else {
                        return Some(Event::Esc);
                    };
                    if next != b'[' && next != b'O' {
                        return Some(Event::Esc);
                    }
                    let mut seq = Vec::with_capacity(24);
                    while seq.len() < 32 {
                        let Some(c) = Self::read_byte_timeout(15) else {
                            break;
                        };
                        seq.push(c);
                        if (0x40..=0x7E).contains(&c) {
                            break;
                        }
                    }
                    parse_csi(&seq)
                }
                b if b < 0x20 => None,
                b if b < 0x80 => Some(Event::Char(b as char)),
                lead => {
                    let needed = if lead & 0xE0 == 0xC0 {
                        1
                    } else if lead & 0xF0 == 0xE0 {
                        2
                    } else if lead & 0xF8 == 0xF0 {
                        3
                    } else {
                        return None;
                    };
                    let mut bytes = vec![lead];
                    for _ in 0..needed {
                        bytes.push(Self::read_byte_timeout(15)?);
                    }
                    std::str::from_utf8(&bytes)
                        .ok()
                        .and_then(|s| s.chars().next())
                        .map(Event::Char)
                }
            }
        }
    }

    fn parse_csi(seq: &[u8]) -> Option<Event> {
        let last = *seq.last()?;
        if seq.starts_with(b"<") {
            let body = std::str::from_utf8(&seq[1..seq.len() - 1]).ok()?;
            let mut parts = body.split(';');
            let btn: u32 = parts.next()?.parse().ok()?;
            let x: u16 = parts.next()?.parse().ok()?;
            let y: u16 = parts.next()?.parse().ok()?;
            if last != b'M' {
                return None;
            }
            return match btn {
                0 => Some(Event::Click {
                    col: x.saturating_sub(1),
                    row: y.saturating_sub(1),
                }),
                64 => Some(Event::WheelUp),
                65 => Some(Event::WheelDown),
                _ => None,
            };
        }
        match last {
            b'A' => Some(Event::Up),
            b'B' => Some(Event::Down),
            b'C' => Some(Event::Right),
            b'D' => Some(Event::Left),
            b'Z' => Some(Event::BackTab),
            b'~' => {
                let s = std::str::from_utf8(&seq[..seq.len() - 1]).ok()?;
                match s {
                    "5" => Some(Event::PageUp),
                    "6" => Some(Event::PageDown),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    impl Drop for Term {
        fn drop(&mut self) {
            let mut out = io::stdout();
            let _ = out.write_all(b"\x1b[0m\x1b[?25h\x1b[?1006l\x1b[?1000l\x1b[?1049l");
            let _ = out.flush();
            unsafe {
                let _ = tcsetattr(STDIN_FD, TCSANOW, &self.orig);
            }
        }
    }
}

pub fn available() -> bool {
    term::is_available()
}

// ============================================================================
// Cell-buffered Canvas (shared across Windows WriteConsoleOutputW & Unix ANSI)
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cell {
    ch: char,
    fg: Rgb,
    bg: Rgb,
    bold: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            fg: TEXT_PRIMARY,
            bg: BG_WINDOW,
            bold: false,
        }
    }
}

#[cfg(unix)]
fn rgb_to_256(c: Rgb) -> u8 {
    let r = c.0 as i32;
    let g = c.1 as i32;
    let b = c.2 as i32;
    let spread = r.max(g).max(b) - r.min(g).min(b);
    if spread <= 12 {
        let gray = (r + g + b) / 3;
        if gray < 6 {
            return 16;
        }
        if gray > 243 {
            return 231;
        }
        let step = ((gray - 8 + 5) / 10).clamp(0, 23);
        return (232 + step) as u8;
    }
    let to_cube = |v: i32| -> u8 {
        const LEVELS: [i32; 6] = [0, 95, 135, 175, 215, 255];
        let mut best = 0u8;
        let mut best_d = i32::MAX;
        for (i, lv) in LEVELS.iter().enumerate() {
            let d = (v - lv).abs();
            if d < best_d {
                best_d = d;
                best = i as u8;
            }
        }
        best
    };
    16 + 36 * to_cube(r) + 6 * to_cube(g) + to_cube(b)
}

struct Canvas {
    cols: u16,
    rows: u16,
    cells: Vec<Cell>,
    #[cfg(unix)]
    prev: Vec<Cell>,
    #[cfg(unix)]
    truecolor: bool,
}

impl Canvas {
    fn new(cols: u16, rows: u16, #[allow(unused_variables)] truecolor: bool) -> Self {
        let n = cols as usize * rows as usize;
        Self {
            cols,
            rows,
            cells: vec![Cell::default(); n],
            #[cfg(unix)]
            prev: vec![
                Cell {
                    ch: '\0',
                    fg: Rgb(0, 0, 0),
                    bg: Rgb(0, 0, 0),
                    bold: false,
                };
                n
            ],
            #[cfg(unix)]
            truecolor,
        }
    }

    fn clear(&mut self, bg: Rgb) {
        self.cells.fill(Cell {
            ch: ' ',
            fg: TEXT_PRIMARY,
            bg,
            bold: false,
        });
    }

    fn set(&mut self, x: u16, y: u16, ch: char, fg: Rgb, bg: Rgb, bold: bool) {
        if x < self.cols && y < self.rows {
            let i = y as usize * self.cols as usize + x as usize;
            self.cells[i] = Cell { ch, fg, bg, bold };
        }
    }

    fn put(&mut self, x: u16, y: u16, fg: Rgb, bg: Rgb, bold: bool, text: &str) {
        let mut cx = x;
        for ch in text.chars() {
            if cx >= self.cols {
                break;
            }
            self.set(cx, y, ch, fg, bg, bold);
            cx += 1;
        }
    }

    fn put_center(&mut self, x: u16, y: u16, w: u16, fg: Rgb, bg: Rgb, bold: bool, text: &str) {
        let len = text.chars().count() as u16;
        let sx = if len < w { x + (w - len) / 2 } else { x };
        self.put(sx, y, fg, bg, bold, &truncate_chars(text, w as usize));
    }

    fn fill(&mut self, x: u16, y: u16, w: u16, bg: Rgb) {
        for dx in 0..w {
            self.set(x + dx, y, ' ', TEXT_PRIMARY, bg, false);
        }
    }

    fn fill_rect(&mut self, x: u16, y: u16, w: u16, h: u16, bg: Rgb) {
        for dy in 0..h {
            self.fill(x, y + dy, w, bg);
        }
    }

    fn hline(&mut self, x: u16, y: u16, w: u16, fg: Rgb, bg: Rgb) {
        for dx in 0..w {
            self.set(x + dx, y, '─', fg, bg, false);
        }
    }

    fn draw_box(&mut self, x: u16, y: u16, w: u16, h: u16, fg: Rgb, bg: Rgb) {
        if w < 2 || h < 2 {
            return;
        }
        self.set(x, y, '┌', fg, bg, false);
        self.set(x + w - 1, y, '┐', fg, bg, false);
        self.set(x, y + h - 1, '└', fg, bg, false);
        self.set(x + w - 1, y + h - 1, '┘', fg, bg, false);
        for dx in 1..w - 1 {
            self.set(x + dx, y, '─', fg, bg, false);
            self.set(x + dx, y + h - 1, '─', fg, bg, false);
        }
        for dy in 1..h - 1 {
            self.set(x, y + dy, '│', fg, bg, false);
            self.set(x + w - 1, y + dy, '│', fg, bg, false);
            for dx in 1..w - 1 {
                self.set(x + dx, y + dy, ' ', TEXT_PRIMARY, bg, false);
            }
        }
    }

    #[cfg(windows)]
    fn flush(&mut self, t: &term::Term) -> io::Result<()> {
        let mut buf = Vec::with_capacity(self.cells.len());
        for c in &self.cells {
            let mut u = [0u16; 2];
            let encoded = c.ch.encode_utf16(&mut u);
            let ch = if encoded.len() == 1 { encoded[0] } else { b'?' as u16 };
            buf.push(term::CharInfo {
                unicode_char: ch,
                attributes: term::win_attr(c.fg, c.bg, c.bold),
            });
        }
        t.write_cells(&buf, self.cols, self.rows);
        Ok(())
    }

    #[cfg(unix)]
    fn flush(&mut self, _t: &term::Term) -> io::Result<()> {
        use std::fmt::Write as _;
        let mut out = String::with_capacity(self.cols as usize * 8);
        let mut last_fg: Option<Rgb> = None;
        let mut last_bg: Option<Rgb> = None;
        let mut last_bold: Option<bool> = None;
        let mut cursor_next: Option<(u16, u16)> = None;

        for y in 0..self.rows {
            for x in 0..self.cols {
                let i = y as usize * self.cols as usize + x as usize;
                let c = self.cells[i];
                if c == self.prev[i] {
                    continue;
                }
                self.prev[i] = c;
                if cursor_next != Some((x, y)) {
                    let _ = write!(out, "\x1b[{};{}H", y + 1, x + 1);
                }
                if last_bold != Some(c.bold) {
                    if c.bold {
                        out.push_str("\x1b[1m");
                    } else {
                        out.push_str("\x1b[22m");
                    }
                    last_bold = Some(c.bold);
                }
                if last_fg != Some(c.fg) {
                    if self.truecolor {
                        let _ = write!(out, "\x1b[38;2;{};{};{}m", c.fg.0, c.fg.1, c.fg.2);
                    } else {
                        let _ = write!(out, "\x1b[38;5;{}m", rgb_to_256(c.fg));
                    }
                    last_fg = Some(c.fg);
                }
                if last_bg != Some(c.bg) {
                    if self.truecolor {
                        let _ = write!(out, "\x1b[48;2;{};{};{}m", c.bg.0, c.bg.1, c.bg.2);
                    } else {
                        let _ = write!(out, "\x1b[48;5;{}m", rgb_to_256(c.bg));
                    }
                    last_bg = Some(c.bg);
                }
                out.push(c.ch);
                cursor_next = Some((x + 1, y));
            }
        }
        if !out.is_empty() {
            let mut stdout = io::stdout().lock();
            stdout.write_all(out.as_bytes())?;
            stdout.flush()?;
        }
        Ok(())
    }
}

// ============================================================================
// Text Helpers
// ============================================================================

fn truncate_chars(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max {
        return s.to_string();
    }
    if max == 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('…');
    out
}

fn wrap_chars(s: &str, max_w: usize, max_lines: usize) -> Vec<String> {
    if max_w == 0 || max_lines == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for word in s.split_whitespace() {
        let wl = word.chars().count();
        if cur_len == 0 {
            if wl <= max_w {
                cur.push_str(word);
                cur_len = wl;
            } else {
                cur = truncate_chars(word, max_w);
                cur_len = cur.chars().count();
            }
        } else if cur_len + 1 + wl <= max_w {
            cur.push(' ');
            cur.push_str(word);
            cur_len += 1 + wl;
        } else {
            lines.push(cur);
            if lines.len() >= max_lines {
                return lines;
            }
            cur = if wl <= max_w {
                word.to_string()
            } else {
                truncate_chars(word, max_w)
            };
            cur_len = cur.chars().count();
        }
    }
    if !cur.is_empty() && lines.len() < max_lines {
        lines.push(cur);
    }
    lines
}

// ============================================================================
// Application State & Navigation
// ============================================================================

enum Msg {
    Line(String),
    Done(bool),
    UpdateAvailable(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PatchState {
    Checking,
    Unpatched,
    Patched,
    NotFound,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Patch,
    Restore,
    ClearCache,
    Shortcut,
    UpdateBtn,
    TabBtn(Tab),
    Opt(usize),
    AsarInput,
    StatusBtn,
    ResetBtn,
    LogArea,
}

#[derive(Clone, Copy)]
struct Hit {
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    target: Focus,
}

impl Hit {
    fn contains(self, col: u16, row: u16) -> bool {
        col >= self.x && col < self.x + self.w && row >= self.y && row < self.y + self.h
    }
}

struct App {
    enabled: [bool; OPTS.len()],
    tab: Tab,
    scroll: [usize; 6],
    dev_unlocked: bool,
    /// Options as recorded in the currently patched client (None: not patched / unknown).
    applied: Option<[bool; OPTS.len()]>,
    /// Load toggles from the patched client on the next status result.
    sync_from_applied: bool,
    log_scroll: usize,
    asar: String,
    editing_asar: bool,
    focus: Focus,
    running: bool,
    silent: bool,
    active_task: String,
    logs: Vec<String>,
    tgc_version: Option<String>,
    patch_state: PatchState,
    feedback: Option<(String, Rgb)>,
    update_available: Option<String>,
    updated_to: Option<String>,
    hits: Vec<Hit>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

/// Rebuilds the toggle state from the CLI options recorded in a patched client.
fn enabled_from_args(args: &[String]) -> [bool; OPTS.len()] {
    let muted: Vec<&str> = args
        .iter()
        .filter_map(|a| a.strip_prefix("--mute-notifs="))
        .flat_map(|s| s.split(','))
        .collect();
    let mut en = [false; OPTS.len()];
    for (i, o) in OPTS.iter().enumerate() {
        if !o.is_supported() {
            continue;
        }
        en[i] = if !o.notif_cat.is_empty() {
            muted.contains(&o.notif_cat)
        } else if !o.flag_when_off.is_empty() && args.iter().any(|a| a == o.flag_when_off) {
            false
        } else if !o.flag_when_on.is_empty() && args.iter().any(|a| a == o.flag_when_on) {
            true
        } else {
            o.default_on
        };
    }
    en
}

fn tab_opt_indices(tab: Tab) -> Vec<usize> {
    OPTS.iter()
        .enumerate()
        .filter(|(_, o)| o.tab == tab)
        .map(|(i, _)| i)
        .collect()
}

fn tab_counts(enabled: &[bool; OPTS.len()], tab: Tab) -> (usize, usize) {
    let mut on = 0usize;
    let mut total = 0usize;
    for (i, o) in OPTS.iter().enumerate() {
        if o.tab == tab && o.is_supported() {
            total += 1;
            if enabled[i] {
                on += 1;
            }
        }
    }
    (on, total)
}

impl App {
    fn new() -> Self {
        let mut enabled = [false; OPTS.len()];
        for (i, opt) in OPTS.iter().enumerate() {
            enabled[i] = opt.default_on && opt.is_supported();
        }
        let (tx, rx) = channel();
        let mut app = Self {
            enabled,
            tab: Tab::Main,
            scroll: [0; 6],
            dev_unlocked: false,
            applied: None,
            sync_from_applied: true,
            log_scroll: 0,
            asar: String::new(),
            editing_asar: false,
            focus: Focus::Patch,
            running: false,
            silent: false,
            active_task: String::new(),
            logs: Vec::new(),
            tgc_version: None,
            patch_state: PatchState::Checking,
            feedback: None,
            update_available: None,
            updated_to: None,
            hits: Vec::new(),
            tx,
            rx,
        };
        app.start_status_check(true);
        app
    }

    fn visible_tabs(&self) -> &'static [Tab] {
        if self.dev_unlocked {
            &ALL_TABS[..]
        } else {
            &ALL_TABS[..5]
        }
    }

    /// Hidden developer tab: toggled with the backtick / `ё` key.
    fn toggle_dev(&mut self) {
        self.dev_unlocked = !self.dev_unlocked;
        if self.dev_unlocked {
            self.feedback = Some((
                "DEV-режим включён: вкладка 6 (` или ё — скрыть)".to_string(),
                STATUS_OK,
            ));
        } else {
            if self.tab == Tab::Dev {
                self.switch_tab(Tab::Main);
            }
            self.feedback = Some(("DEV-режим выключен".to_string(), TEXT_MUTED));
        }
    }

    fn reset_defaults(&mut self) {
        for (i, opt) in OPTS.iter().enumerate() {
            self.enabled[i] = opt.default_on && opt.is_supported();
        }
        self.feedback = Some(("настройки сброшены к рекомендуемым".to_string(), STATUS_OK));
    }

    fn set_all_notifs(&mut self, value: bool) {
        for (i, opt) in OPTS.iter().enumerate() {
            if opt.tab == Tab::Notifs && opt.is_supported() {
                self.enabled[i] = value;
            }
        }
        let msg = if value {
            "скрыты все категории уведомлений"
        } else {
            "включены все категории уведомлений"
        };
        self.feedback = Some((msg.to_string(), TEXT_MUTED));
    }

    fn set_info_notifs(&mut self) {
        for (i, opt) in OPTS.iter().enumerate() {
            if opt.tab == Tab::Notifs && opt.is_supported() {
                self.enabled[i] = crate::patcher::INFO_ONLY_NOTIF_CATS.contains(&opt.notif_cat);
            }
        }
        self.feedback = Some(("скрыты инфо-уведомления".to_string(), TEXT_MUTED));
    }

    fn recommended_counts(&self) -> (usize, usize) {
        let total = OPTS
            .iter()
            .filter(|o| o.recommended && o.is_supported() && o.tab != Tab::Dev)
            .count();
        let on = OPTS
            .iter()
            .enumerate()
            .filter(|(i, o)| o.recommended && o.is_supported() && o.tab != Tab::Dev && self.enabled[*i])
            .count();
        (on, total)
    }

    fn optional_on_count(&self) -> usize {
        OPTS.iter()
            .enumerate()
            .filter(|(i, o)| !o.recommended && o.is_supported() && o.tab != Tab::Dev && self.enabled[*i])
            .count()
    }

    fn selected_notif_cats(&self) -> Vec<&'static str> {
        OPTS.iter()
            .enumerate()
            .filter(|(i, o)| !o.notif_cat.is_empty() && o.is_supported() && self.enabled[*i])
            .map(|(_, o)| o.notif_cat)
            .collect()
    }

    fn patch_args(&self) -> Vec<String> {
        let mut args = vec!["--cli".to_string()];
        for (i, spec) in OPTS.iter().enumerate() {
            if !spec.is_supported() || !spec.notif_cat.is_empty() {
                continue;
            }
            if !self.enabled[i] && !spec.flag_when_off.is_empty() {
                args.push(spec.flag_when_off.to_string());
            } else if self.enabled[i] && !spec.flag_when_on.is_empty() {
                args.push(spec.flag_when_on.to_string());
            }
        }
        let cats = self.selected_notif_cats();
        if !cats.is_empty() {
            args.push(format!("--mute-notifs={}", cats.join(",")));
        }
        let asar = self.asar.trim();
        if !asar.is_empty() {
            args.push("--asar".to_string());
            args.push(asar.to_string());
        }
        args
    }

    fn start_status_check(&mut self, silent: bool) {
        let mut args = vec!["--status".to_string()];
        let asar = self.asar.trim();
        if !asar.is_empty() {
            args.push("--asar".to_string());
            args.push(asar.to_string());
        }
        self.spawn_task("Статус", args, silent);
    }

    fn spawn_task(&mut self, label: &str, args: Vec<String>, silent: bool) {
        if self.running {
            return;
        }
        self.running = true;
        self.silent = silent;
        self.active_task = label.to_string();
        if !silent {
            self.logs.clear();
            self.log_scroll = 0;
            self.feedback = None;
            self.logs.push(format!(">>> tgc-patch {}", args.join(" ")));
        }
        let tx = self.tx.clone();
        thread::spawn(move || {
            let exe = match std::env::current_exe() {
                Ok(e) => e,
                Err(err) => {
                    let _ = tx.send(Msg::Line(format!("[ERR] {err}")));
                    let _ = tx.send(Msg::Done(false));
                    return;
                }
            };
            let mut cmd = Command::new(exe);
            cmd.args(&args).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(err) => {
                    let _ = tx.send(Msg::Line(format!("[ERR] {err}")));
                    let _ = tx.send(Msg::Done(false));
                    return;
                }
            };
            let tx_out = tx.clone();
            let h_out = child.stdout.take().map(|out| {
                thread::spawn(move || {
                    for line in lossy_lines(out) {
                        let _ = tx_out.send(Msg::Line(line));
                    }
                })
            });
            let tx_err = tx.clone();
            let h_err = child.stderr.take().map(|err| {
                thread::spawn(move || {
                    for line in lossy_lines(err) {
                        let _ = tx_err.send(Msg::Line(line));
                    }
                })
            });
            let ok = child.wait().map(|s| s.success()).unwrap_or(false);
            if let Some(h) = h_out {
                let _ = h.join();
            }
            if let Some(h) = h_err {
                let _ = h.join();
            }
            let _ = tx.send(Msg::Done(ok));
        });
    }

    fn parse_status(&mut self, raw: &str, ok: bool) {
        if !ok {
            self.tgc_version = None;
            self.patch_state = PatchState::NotFound;
            return;
        }
        let mut found_ver = None;
        let mut found_state = PatchState::Unknown;
        let mut found_args: Option<Vec<String>> = None;
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("TGC version:") {
                let v = rest.trim();
                if !v.is_empty() && v != "unknown" {
                    found_ver = Some(v.to_string());
                }
            } else if let Some(rest) = line.strip_prefix("Applied args:") {
                let r = rest.trim();
                if r == "(none)" {
                    found_args = Some(Vec::new());
                } else if !r.is_empty() && r != "unknown" {
                    found_args = Some(r.split_whitespace().map(String::from).collect());
                }
            } else if let Some(rest) = line.strip_prefix("Patch state:") {
                let s = rest.trim().to_ascii_uppercase();
                found_state = if s.contains("PATCHED") && !s.contains("UNPATCHED") {
                    PatchState::Patched
                } else if s.contains("ORIGINAL") || s.contains("UNPATCHED") {
                    PatchState::Unpatched
                } else {
                    PatchState::Unknown
                };
            }
        }
        self.tgc_version = found_ver;
        self.patch_state = found_state;
        self.applied = match (&self.patch_state, found_args) {
            (PatchState::Patched, Some(a)) => Some(enabled_from_args(&a)),
            _ => None,
        };
        if self.sync_from_applied {
            if let Some(a) = self.applied {
                self.enabled = a;
            }
            self.sync_from_applied = false;
        }
    }

    fn drain_messages(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            match msg {
                Msg::UpdateAvailable(ver) => {
                    self.update_available = Some(ver);
                }
                Msg::Line(line) => {
                    if self.active_task == "Статус" && self.silent {
                        self.logs.push(line);
                    } else {
                        self.logs.push(line);
                    }
                }
                Msg::Done(ok) => {
                    let task = self.active_task.clone();
                    let was_silent = self.silent;
                    self.running = false;
                    self.silent = false;
                    if task == "Статус" {
                        let joined = self.logs.join("\n");
                        self.parse_status(&joined, ok);
                        if !was_silent {
                            self.feedback = Some((
                                if ok {
                                    "статус обновлён".to_string()
                                } else {
                                    "не удалось проверить статус".to_string()
                                },
                                if ok { STATUS_OK } else { STATUS_ERR },
                            ));
                        } else {
                            self.logs.clear();
                        }
                    } else {
                        if ok && task == "Обновление" {
                            self.updated_to = self.update_available.take();
                        }
                        self.feedback = Some((
                            if ok {
                                format!("{task}: готово")
                            } else {
                                format!("{task}: ошибка")
                            },
                            if ok { STATUS_OK } else { STATUS_ERR },
                        ));
                        if matches!(task.as_str(), "Патч" | "Откат") {
                            self.sync_from_applied = true;
                            self.start_status_check(true);
                        }
                    }
                }
            }
        }
        changed
    }

    fn switch_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.editing_asar = false;
        self.focus = match tab {
            Tab::System => Focus::AsarInput,
            _ => tab_opt_indices(tab)
                .first()
                .copied()
                .map(Focus::Opt)
                .unwrap_or(Focus::TabBtn(tab)),
        };
    }

    fn tab_focus_items(&self) -> Vec<Focus> {
        if self.tab == Tab::System {
            vec![Focus::AsarInput, Focus::StatusBtn, Focus::ResetBtn]
        } else {
            tab_opt_indices(self.tab)
                .into_iter()
                .map(Focus::Opt)
                .collect()
        }
    }

    fn activate(&mut self, target: Focus) {
        if self.running {
            return;
        }
        match target {
            Focus::Patch => self.spawn_task("Патч", self.patch_args(), false),
            Focus::Restore => {
                let mut args = vec!["--restore".to_string()];
                if !self.asar.trim().is_empty() {
                    args.push("--asar".to_string());
                    args.push(self.asar.trim().to_string());
                }
                self.spawn_task("Откат", args, false);
            }
            Focus::ClearCache => {
                self.spawn_task("Очистка кэша", vec!["--clear-cache".to_string()], false);
            }
            Focus::Shortcut => {
                let mut args = vec!["--shortcut".to_string()];
                if !self.asar.trim().is_empty() {
                    args.push("--asar".to_string());
                    args.push(self.asar.trim().to_string());
                }
                self.spawn_task("Ярлык", args, false);
            }
            Focus::UpdateBtn => {
                if self.update_available.is_some() {
                    self.spawn_task("Обновление", vec!["--update".to_string()], false);
                }
            }
            Focus::TabBtn(t) => self.switch_tab(t),
            Focus::Opt(i) => {
                if let Some(spec) = OPTS.get(i) {
                    if spec.is_supported() {
                        self.enabled[i] = !self.enabled[i];
                    }
                }
            }
            Focus::AsarInput => self.editing_asar = !self.editing_asar,
            Focus::StatusBtn => self.start_status_check(false),
            Focus::ResetBtn => self.reset_defaults(),
            Focus::LogArea => {}
        }
    }

    fn move_vertical(&mut self, delta: isize) {
        let items = self.tab_focus_items();
        if items.is_empty() {
            return;
        }
        if let Some(pos) = items.iter().position(|f| *f == self.focus) {
            let next = (pos as isize + delta).clamp(0, items.len() as isize - 1) as usize;
            self.focus = items[next];
        } else {
            self.focus = if delta >= 0 {
                items[0]
            } else {
                *items.last().unwrap()
            };
        }
    }

    fn handle_event(&mut self, ev: Event) -> bool {
        if self.editing_asar {
            match ev {
                Event::Esc | Event::Enter => {
                    self.editing_asar = false;
                    return false;
                }
                Event::Backspace => {
                    self.asar.pop();
                    return false;
                }
                Event::Char(c) => {
                    if self.asar.len() < 260 {
                        self.asar.push(c);
                    }
                    return false;
                }
                Event::Quit => return true,
                _ => return false,
            }
        }

        match ev {
            Event::Quit => return true,
            Event::Esc => return true,
            Event::Char('q') | Event::Char('Q') | Event::Char('й') | Event::Char('Й') => {
                return true
            }
            Event::Char('1') => self.switch_tab(Tab::Main),
            Event::Char('2') => self.switch_tab(Tab::Perf),
            Event::Char('3') => self.switch_tab(Tab::Misc),
            Event::Char('4') => self.switch_tab(Tab::Notifs),
            Event::Char('5') => self.switch_tab(Tab::System),
            Event::Char('6') if self.dev_unlocked => self.switch_tab(Tab::Dev),
            Event::Char('`') | Event::Char('~') | Event::Char('ё') | Event::Char('Ё') => self.toggle_dev(),
            Event::Char('u') | Event::Char('U') | Event::Char('г') | Event::Char('Г') => {
                self.activate(Focus::UpdateBtn);
            }
            Event::Char('i') | Event::Char('I') | Event::Char('ш') | Event::Char('Ш') => {
                if self.tab == Tab::Notifs {
                    self.set_info_notifs();
                }
            }
            Event::Char('a') | Event::Char('A') | Event::Char('ф') | Event::Char('Ф') => {
                if self.tab == Tab::Notifs {
                    self.set_all_notifs(true);
                }
            }
            Event::Char('n') | Event::Char('N') | Event::Char('т') | Event::Char('Т') => {
                if self.tab == Tab::Notifs {
                    self.set_all_notifs(false);
                }
            }
            Event::Tab => {
                let next = (self.tab.index() + 1) % self.visible_tabs().len();
                self.switch_tab(self.visible_tabs()[next]);
            }
            Event::BackTab => {
                let prev = (self.tab.index() + self.visible_tabs().len() - 1) % self.visible_tabs().len();
                self.switch_tab(self.visible_tabs()[prev]);
            }
            Event::Left => {
                let prev = (self.tab.index() + self.visible_tabs().len() - 1) % self.visible_tabs().len();
                self.switch_tab(self.visible_tabs()[prev]);
            }
            Event::Right => {
                let next = (self.tab.index() + 1) % self.visible_tabs().len();
                self.switch_tab(self.visible_tabs()[next]);
            }
            Event::Up | Event::WheelUp => {
                if self.running {
                    self.log_scroll = self.log_scroll.saturating_add(1);
                } else {
                    self.move_vertical(-1);
                }
            }
            Event::Down | Event::WheelDown => {
                if self.running {
                    self.log_scroll = self.log_scroll.saturating_sub(1);
                } else {
                    self.move_vertical(1);
                }
            }
            Event::PageUp => {
                if self.running {
                    self.log_scroll = self.log_scroll.saturating_add(6);
                } else {
                    self.move_vertical(-5);
                }
            }
            Event::PageDown => {
                if self.running {
                    self.log_scroll = self.log_scroll.saturating_sub(6);
                } else {
                    self.move_vertical(5);
                }
            }
            Event::Space => {
                if matches!(self.focus, Focus::Opt(_)) || self.focus == Focus::AsarInput {
                    self.activate(self.focus);
                }
            }
            Event::Enter => {
                if matches!(self.focus, Focus::Opt(_)) {
                    self.activate(Focus::Patch);
                } else {
                    self.activate(self.focus);
                }
            }
            Event::Click { col, row } => {
                if let Some(hit) = self.hits.iter().rev().find(|h| h.contains(col, row)).copied() {
                    self.focus = hit.target;
                    self.activate(hit.target);
                }
            }
            Event::Char(_) | Event::Resize | Event::Backspace => {}
        }
        false
    }

    fn status_badge(&self) -> (&'static str, Rgb) {
        match self.patch_state {
            PatchState::Checking => ("[проверка…]", TEXT_DIM),
            PatchState::Patched => ("[пропатчен]", STATUS_OK),
            PatchState::Unpatched => ("[оригинал]", STATUS_WARN),
            PatchState::NotFound => ("[не найден]", STATUS_ERR),
            PatchState::Unknown => ("[неизвестно]", TEXT_DIM),
        }
    }

    fn render(&mut self, cv: &mut Canvas) {
        self.hits.clear();
        let cols = cv.cols;
        let rows = cv.rows;
        cv.clear(BG_WINDOW);

        let card_w = cols.min(92).max(20);
        let card_h = rows.min(30).max(16);
        let card_x = cols.saturating_sub(card_w) / 2;
        let card_y = rows.saturating_sub(card_h) / 2;
        cv.draw_box(card_x, card_y, card_w, card_h, BORDER_SUBTLE, BG_WINDOW);

        let ix = card_x + 2;
        let iw = card_w.saturating_sub(4);
        let mut y = card_y + 1;

        // --- Header row 1: Title + status badge + [ ПРОПАТЧИТЬ ] ---
        let patch_w = 22u16.min(iw / 2);
        let patch_x = ix + iw.saturating_sub(patch_w);
        let title = match &self.tgc_version {
            Some(v) => format!("Tortuga Game Club {v}"),
            None => "Tortuga Game Club".to_string(),
        };
        let max_title = iw.saturating_sub(patch_w + 2) as usize;
        let t_str = truncate_chars(&title, max_title);
        cv.put(ix, y, TEXT_PRIMARY, BG_WINDOW, true, &t_str);
        let (badge, badge_col) = self.status_badge();
        let bx = ix + t_str.chars().count() as u16 + 1;
        if bx + badge.chars().count() as u16 <= patch_x.saturating_sub(1) {
            cv.put(bx, y, badge_col, BG_WINDOW, false, badge);
        }
        let patch_bg = if self.running {
            AMBER_DISABLED
        } else if self.focus == Focus::Patch {
            AMBER_FOCUS
        } else {
            AMBER_FILL
        };
        let patch_label = if self.running {
            "  выполняется…  "
        } else {
            "ПРОПАТЧИТЬ [⏎]"
        };
        cv.fill(patch_x, y, patch_w, patch_bg);
        cv.put_center(patch_x, y, patch_w, AMBER_TEXT, patch_bg, true, patch_label);
        self.hits.push(Hit {
            x: patch_x,
            y,
            w: patch_w,
            h: 1,
            target: Focus::Patch,
        });
        y += 1;

        // --- Header row 2: Summary / feedback / update notice ---
        let (rec_on, rec_total) = self.recommended_counts();
        let opt_on = self.optional_on_count();
        let info_max = iw.saturating_sub(1) as usize;
        if self.running && !self.silent {
            let msg = format!("Выполняется: {}…", self.active_task);
            cv.put(ix, y, STATUS_WARN, BG_WINDOW, false, &truncate_chars(&msg, info_max));
        } else if let Some((msg, col)) = &self.feedback {
            cv.put(ix, y, *col, BG_WINDOW, false, &truncate_chars(msg, info_max));
        } else if let Some(ver) = &self.updated_to {
            let msg = format!("Обновлено до v{ver} — перезапустите программу");
            cv.put(ix, y, STATUS_OK, BG_WINDOW, false, &truncate_chars(&msg, info_max));
        } else if let Some(ver) = &self.update_available {
            let msg = format!(
                "tgc-patch v{} → доступна v{ver} [Обновить (u)]",
                env!("CARGO_PKG_VERSION")
            );
            let disp = truncate_chars(&msg, info_max);
            cv.put(ix, y, AMBER_FOCUS, BG_WINDOW, true, &disp);
            self.hits.push(Hit {
                x: ix,
                y,
                w: disp.chars().count() as u16,
                h: 1,
                target: Focus::UpdateBtn,
            });
        } else {
            let msg = format!(
                "tgc-patch v{}{} • реком.: {rec_on}/{rec_total} • опц.: {opt_on}",
                env!("CARGO_PKG_VERSION"),
                if self.dev_unlocked { " DEV" } else { "" }
            );
            cv.put(ix, y, TEXT_DIM, BG_WINDOW, false, &truncate_chars(&msg, info_max));
        }
        y += 1;

        // --- Header row 3: Secondary action buttons ---
        let mut bx = ix;
        for (label, target) in [
            (" Откатить ", Focus::Restore),
            (" Очистить кэш ", Focus::ClearCache),
            (" Ярлык ", Focus::Shortcut),
        ] {
            let w = label.chars().count() as u16;
            if bx + w > ix + iw {
                break;
            }
            let focused = self.focus == target;
            let bg = if focused { BG_BTN_SEC_FOCUS } else { BG_BTN_SEC };
            let fg = if focused { TEXT_PRIMARY } else { TEXT_MUTED };
            cv.put(bx, y, fg, bg, focused, label);
            self.hits.push(Hit {
                x: bx,
                y,
                w,
                h: 1,
                target,
            });
            bx += w + 2;
        }
        y += 1;

        // Divider above tabs
        cv.hline(ix, y, iw, BORDER_SUBTLE, BG_WINDOW);
        y += 1;

        // --- Tab bar ---
        let mut tx = ix;
        for (i, tab) in self.visible_tabs().iter().enumerate() {
            let active = self.tab == *tab;
            let label = if *tab == Tab::System {
                format!(" {} {} ", i + 1, tab.label())
            } else {
                let (on, total) = tab_counts(&self.enabled, *tab);
                format!(" {} {} {on}/{total} ", i + 1, tab.label())
            };
            let w = label.chars().count() as u16;
            if tx + w > ix + iw {
                break;
            }
            let bg = if active { BG_TAB_ACTIVE } else { BG_BTN_SEC };
            let fg = if active { AMBER_FOCUS } else { TEXT_MUTED };
            cv.put(tx, y, fg, bg, active, &label);
            self.hits.push(Hit {
                x: tx,
                y,
                w,
                h: 1,
                target: Focus::TabBtn(*tab),
            });
            tx += w + 1;
        }
        y += 1;

        cv.hline(ix, y, iw, BORDER_SUBTLE, BG_WINDOW);
        y += 1;

        // Reserve bottom: divider (1) + desc title (1) + desc body (2) + footer (1) = 5 + border (1)
        let footer_y = card_y + card_h - 2;
        let desc_div_y = footer_y.saturating_sub(5);
        let list_h = desc_div_y.saturating_sub(y) as usize;

        if self.running && !self.silent || (!self.logs.is_empty() && !self.silent && matches!(self.active_task.as_str(), "Патч" | "Откат" | "Очистка кэша" | "Ярлык" | "Обновление" | "Статус")) {
            // Show live log if task running or user just finished a visible task
            self.render_log(cv, ix, y, iw, list_h);
        } else if self.tab == Tab::System {
            self.render_system_tab(cv, ix, y, iw, list_h);
        } else {
            self.render_opt_list(cv, ix, y, iw, list_h);
        }

        // --- Description panel ---
        cv.hline(ix, desc_div_y, iw, BORDER_SUBTLE, BG_WINDOW);
        let (dt, db) = self.description_text();
        cv.put(
            ix,
            desc_div_y + 1,
            AMBER_FOCUS,
            BG_WINDOW,
            true,
            &truncate_chars(&dt, iw as usize),
        );
        let wrapped = wrap_chars(db, iw as usize, 2);
        for (li, line) in wrapped.iter().enumerate() {
            cv.put(ix, desc_div_y + 2 + li as u16, TEXT_MUTED, BG_WINDOW, false, line);
        }

        // --- Footer hints ---
        cv.hline(ix, footer_y.saturating_sub(1), iw, BORDER_SUBTLE, BG_WINDOW);
        let hint = if self.editing_asar {
            "Введите путь к app.asar • Enter / Esc — завершить"
        } else if self.tab == Tab::Notifs {
            "↑↓ выбор  Space скр/показ  i инфо  a все  n снять  1–5  ⏎ патч  q"
        } else {
            "↑↓ выбор  Space вкл/выкл  1–5 вкладки  ⏎ патч  q выход"
        };
        cv.put(
            ix,
            footer_y,
            TEXT_DIM,
            BG_WINDOW,
            false,
            &truncate_chars(hint, iw as usize),
        );
    }

    fn render_opt_list(&mut self, cv: &mut Canvas, x: u16, y: u16, w: u16, h: usize) {
        if h == 0 {
            return;
        }
        let items = tab_opt_indices(self.tab);
        let ti = self.tab.index();
        let focused_pos = match self.focus {
            Focus::Opt(fi) => items.iter().position(|&id| id == fi),
            _ => None,
        };
        if let Some(fp) = focused_pos {
            if fp < self.scroll[ti] {
                self.scroll[ti] = fp;
            } else if fp >= self.scroll[ti] + h {
                self.scroll[ti] = fp + 1 - h;
            }
        }
        let max_scroll = items.len().saturating_sub(h);
        if self.scroll[ti] > max_scroll {
            self.scroll[ti] = max_scroll;
        }
        let start = self.scroll[ti];
        for row in 0..h {
            let idx_in_list = start + row;
            if idx_in_list >= items.len() {
                break;
            }
            let opt_idx = items[idx_in_list];
            let spec = &OPTS[opt_idx];
            let ry = y + row as u16;
            let supported = spec.is_supported();
            let on = supported && self.enabled[opt_idx];
            let is_notif = !spec.notif_cat.is_empty();
            let focused = self.focus == Focus::Opt(opt_idx);
            let bg = if focused { BG_OPT_FOCUS } else { BG_WINDOW };
            cv.fill(x, ry, w, bg);
            let ptr = if focused { "▸" } else { " " };
            let mark = if !supported {
                "  —     "
            } else if is_notif {
                if on { "■ Скрыто" } else { "□ Показ " }
            } else if on {
                "■ Вкл   "
            } else {
                "□ Выкл  "
            };
            let mark_col = if !supported {
                TEXT_DIM
            } else if on {
                if is_notif { STATUS_WARN } else { STATUS_OK }
            } else {
                TEXT_MUTED
            };
            let tag = if !supported {
                "Win"
            } else if is_notif {
                ""
            } else if spec.recommended {
                "реком."
            } else {
                "опц."
            };
            let tag_col = if !supported {
                TEXT_DIM
            } else if spec.recommended {
                TEXT_MUTED
            } else {
                TEXT_DIM
            };
            let changed = self.applied.is_some_and(|a| supported && a[opt_idx] != self.enabled[opt_idx]);
            let (tag, tag_col) = if changed { ("изм.", STATUS_WARN) } else { (tag, tag_col) };
            cv.put(x, ry, AMBER_FOCUS, bg, focused, ptr);
            cv.put(x + 2, ry, mark_col, bg, on, mark);
            let tag_w = tag.chars().count() as u16;
            let max_title = w.saturating_sub(11 + tag_w + if tag_w > 0 { 1 } else { 0 }) as usize;
            let title_col = if !supported {
                TEXT_DIM
            } else if focused || on {
                TEXT_PRIMARY
            } else {
                TEXT_MUTED
            };
            cv.put(
                x + 11,
                ry,
                title_col,
                bg,
                focused,
                &truncate_chars(spec.title, max_title),
            );
            if tag_w > 0 && w > tag_w + 12 {
                cv.put(x + w - tag_w, ry, tag_col, bg, false, tag);
            }
            self.hits.push(Hit {
                x,
                y: ry,
                w,
                h: 1,
                target: Focus::Opt(opt_idx),
            });
        }
    }

    fn render_system_tab(&mut self, cv: &mut Canvas, x: u16, y: u16, w: u16, h: usize) {
        if h < 4 {
            return;
        }
        cv.put(x, y, TEXT_MUTED, BG_WINDOW, false, "Путь к app.asar (пусто = автопоиск):");
        let input_y = y + 1;
        let focused_in = self.focus == Focus::AsarInput || self.editing_asar;
        let bg = if focused_in { BG_OPT_FOCUS } else { BG_PANEL };
        cv.fill(x, input_y, w, bg);
        let disp = if self.asar.is_empty() {
            if self.editing_asar {
                "│".to_string()
            } else {
                "(автопоиск)".to_string()
            }
        } else if self.editing_asar {
            format!("{}│", self.asar)
        } else {
            self.asar.clone()
        };
        let fg = if self.asar.is_empty() && !self.editing_asar {
            TEXT_DIM
        } else {
            TEXT_PRIMARY
        };
        cv.put(
            x + 1,
            input_y,
            fg,
            bg,
            focused_in,
            &truncate_chars(&disp, w.saturating_sub(2) as usize),
        );
        self.hits.push(Hit {
            x,
            y: input_y,
            w,
            h: 1,
            target: Focus::AsarInput,
        });

        let btn_y = y + 3;
        let mut bx = x;
        for (label, target) in [
            (" Проверить статус ", Focus::StatusBtn),
            (" Сбросить к рекомендуемым ", Focus::ResetBtn),
        ] {
            let bw = label.chars().count() as u16;
            if bx + bw > x + w {
                break;
            }
            let focused = self.focus == target;
            let bbg = if focused { BG_BTN_SEC_FOCUS } else { BG_BTN_SEC };
            let bfg = if focused { TEXT_PRIMARY } else { TEXT_MUTED };
            cv.put(bx, btn_y, bfg, bbg, focused, label);
            self.hits.push(Hit {
                x: bx,
                y: btn_y,
                w: bw,
                h: 1,
                target,
            });
            bx += bw + 2;
        }

        if h >= 7 {
            let cats = self.selected_notif_cats();
            let notif_summary = if cats.is_empty() {
                "нет (все показываются)".to_string()
            } else {
                cats.join(", ")
            };
            let tip_lines = wrap_chars(
                &format!("Скрытые уведомления: {notif_summary}"),
                w as usize,
                3,
            );
            for (li, line) in tip_lines.iter().enumerate() {
                if 5 + li >= h {
                    break;
                }
                cv.put(x, y + 5 + li as u16, TEXT_DIM, BG_WINDOW, false, line);
            }
        }
    }

    fn render_log(&mut self, cv: &mut Canvas, x: u16, y: u16, w: u16, h: usize) {
        if h == 0 {
            return;
        }
        cv.fill_rect(x, y, w, h as u16, BG_LOG);
        let max_scroll = self.logs.len().saturating_sub(h);
        if self.log_scroll > max_scroll {
            self.log_scroll = max_scroll;
        }
        let end = self.logs.len().saturating_sub(self.log_scroll);
        let start = end.saturating_sub(h);
        for (row, line) in self.logs[start..end].iter().enumerate() {
            let col = if line.starts_with("[OK]") {
                STATUS_OK
            } else if line.starts_with("[ERR]") || line.starts_with("Error") {
                STATUS_ERR
            } else if line.starts_with("[WARN]") {
                STATUS_WARN
            } else if line.starts_with(">>>") {
                AMBER_FOCUS
            } else {
                TEXT_MUTED
            };
            cv.put(
                x + 1,
                y + row as u16,
                col,
                BG_LOG,
                false,
                &truncate_chars(line, w.saturating_sub(2) as usize),
            );
        }
        self.hits.push(Hit {
            x,
            y,
            w,
            h: h as u16,
            target: Focus::LogArea,
        });
    }

    fn description_text(&self) -> (String, &'static str) {
        match self.focus {
            Focus::Opt(i) if i < OPTS.len() => {
                let s = &OPTS[i];
                let state = if !s.is_supported() {
                    "только Windows"
                } else if !s.notif_cat.is_empty() {
                    if self.enabled[i] { "скрыто" } else { "показывается" }
                } else if self.enabled[i] {
                    "включено"
                } else {
                    "выключено"
                };
                (format!("{} ({state})", s.title), s.desc)
            }
            Focus::AsarInput => (
                "Путь к app.asar".to_string(),
                "Оставьте пустым для автопоиска. Нажмите Space/Enter или кликните, чтобы изменить вручную.",
            ),
            Focus::StatusBtn => (
                "Проверить статус".to_string(),
                "Запрашивает версию Tortuga Game Club, состояние патча и размер кэша SwfFastCache.",
            ),
            Focus::ResetBtn => (
                "Сбросить настройки".to_string(),
                "Включает все рекомендуемые оптимизации и отключает опциональные патчи.",
            ),
            Focus::Restore => (
                "Откатить".to_string(),
                "Восстанавливает оригинальный app.asar из app.asar.bak, mms.cfg и настройки GPU.",
            ),
            Focus::ClearCache => (
                "Очистить кэш".to_string(),
                "Удаляет папку SwfFastCache с кэшированными ресурсами и аватарками.",
            ),
            Focus::Shortcut => (
                "Ярлык прямого запуска".to_string(),
                "Создаёт ярлык запуска Аватарии (app=1) напрямую в обход окна лаунчера.",
            ),
            _ => (
                "Готово к патчу".to_string(),
                "Переключайте вкладки 1–5 или ←/→. Включите нужные опции и нажмите Enter.",
            ),
        }
    }
}

pub fn run() -> Result<(), String> {
    let mut term = term::Term::enter().map_err(|e| format!("Failed to initialize TUI: {e}"))?;
    #[cfg(unix)]
    let truecolor = term::supports_truecolor();
    #[cfg(windows)]
    let truecolor = false;
    let (cols, rows) = term.size();
    let mut canvas = Canvas::new(cols, rows, truecolor);
    let mut app = App::new();
    term.set_title(&format!("TGC Patch v{}", env!("CARGO_PKG_VERSION")));

    {
        let tx = app.tx.clone();
        thread::spawn(move || {
            if let Ok(Some(info)) = crate::updater::check_for_update() {
                let _ = tx.send(Msg::UpdateAvailable(info.version));
            }
        });
    }

    let mut dirty = true;
    let mut last_draw = Instant::now() - Duration::from_secs(1);

    loop {
        if app.drain_messages() {
            dirty = true;
        }
        let (cols, rows) = term.size();
        if cols != canvas.cols || rows != canvas.rows {
            canvas = Canvas::new(cols, rows, truecolor);
            dirty = true;
        }
        if dirty && last_draw.elapsed() >= Duration::from_millis(16) {
            app.render(&mut canvas);
            let _ = canvas.flush(&term);
            dirty = false;
            last_draw = Instant::now();
        }
        let wait = if app.running || dirty {
            Duration::from_millis(30)
        } else {
            Duration::from_millis(120)
        };
        if let Some(ev) = term.poll_event(wait) {
            if app.handle_event(ev) {
                break;
            }
            dirty = true;
        }
    }
    Ok(())
}

fn lossy_lines<R: Read>(r: R) -> impl Iterator<Item = String> {
    let mut rd = BufReader::new(r);
    std::iter::from_fn(move || {
        let mut buf = Vec::new();
        match rd.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(String::from_utf8_lossy(&buf).trim_end().to_string()),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_args_enable_recommended_only() {
        let app = App::new();
        let expected_rec = OPTS
            .iter()
            .filter(|o| o.recommended && o.is_supported() && o.tab != Tab::Dev)
            .count();
        assert_eq!(app.recommended_counts(), (expected_rec, expected_rec));
        assert_eq!(app.optional_on_count(), 0);
        assert_eq!(app.patch_args(), vec!["--cli"]);
    }

    #[test]
    fn disabling_recommended_emits_opt_out_flags() {
        let mut app = App::new();
        for i in 0..OPTS.len() {
            app.enabled[i] = false;
        }
        let expected_rec = OPTS
            .iter()
            .filter(|o| o.recommended && o.is_supported() && o.tab != Tab::Dev)
            .count();
        assert_eq!(app.recommended_counts(), (0, expected_rec));
        let mut expected = vec!["--cli"];
        for o in &OPTS {
            if o.is_supported() && !o.flag_when_off.is_empty() {
                expected.push(o.flag_when_off);
            }
        }
        assert_eq!(app.patch_args(), expected);
    }

    #[test]
    fn granular_notifs_and_editable_transfer_flags() {
        let mut app = App::new();
        let et_idx = OPTS.iter().position(|o| o.flag_when_on == "--editable-transfer").unwrap();
        let jp_idx = OPTS.iter().position(|o| o.notif_cat == "fortune_jackpot").unwrap();
        let ev_idx = OPTS.iter().position(|o| o.notif_cat == "events_created").unwrap();
        app.enabled[et_idx] = true;
        app.enabled[jp_idx] = true;
        app.enabled[ev_idx] = true;
        assert_eq!(
            app.patch_args(),
            vec!["--cli", "--editable-transfer", "--mute-notifs=fortune_jackpot,events_created"]
        );
        app.set_all_notifs(true);
        assert_eq!(app.selected_notif_cats().len(), crate::patcher::ALL_NOTIF_CATS.len());
        app.set_info_notifs();
        assert_eq!(app.selected_notif_cats().len(), crate::patcher::INFO_ONLY_NOTIF_CATS.len());
        app.set_all_notifs(false);
        assert_eq!(app.selected_notif_cats().len(), 0);
    }

    #[test]
    fn windows_only_options_match_platform_flags() {
        for (i, o) in OPTS.iter().enumerate() {
            let want_win_only = o.flag_when_off == "--no-dpi" || o.flag_when_off == "--no-auto-priority";
            assert_eq!(o.windows_only, want_win_only, "option {i} ({})", o.title);
        }
    }

    #[test]
    fn notif_cats_match_patcher_catalog() {
        let tui_cats: Vec<&str> = OPTS
            .iter()
            .filter(|o| !o.notif_cat.is_empty())
            .map(|o| o.notif_cat)
            .collect();
        for cat in crate::patcher::ALL_NOTIF_CATS {
            assert!(tui_cats.contains(cat), "missing notif cat in TUI: {cat}");
        }
        assert_eq!(tui_cats.len(), crate::patcher::ALL_NOTIF_CATS.len());
    }

    #[test]
    fn render_all_tabs_fit_80x24() {
        let mut app = App::new();
        app.tgc_version = Some("1.28.2".to_string());
        app.patch_state = PatchState::Patched;
        let mut cv = Canvas::new(80, 24, false);
        for tab in ALL_TABS {
            app.switch_tab(tab);
            app.render(&mut cv);
            for h in &app.hits {
                assert!(h.x + h.w <= 80 && h.y + h.h <= 24);
            }
        }
    }

    #[test]
    fn wrap_and_truncate_handle_cyrillic() {
        assert_eq!(truncate_chars("Привет мир", 6), "Приве…");
        let lines = wrap_chars("один два три четыре пять", 10, 4);
        assert!(lines.len() >= 2);
    }

    #[cfg(windows)]
    #[test]
    fn win16_contrast_never_collides() {
        for (fg, bg) in [
            (TEXT_PRIMARY, BG_WINDOW),
            (TEXT_MUTED, BG_WINDOW),
            (AMBER_TEXT, AMBER_FILL),
            (STATUS_OK, BG_WINDOW),
            (STATUS_ERR, BG_WINDOW),
            (AMBER_FOCUS, BG_TAB_ACTIVE),
        ] {
            let a = term::win_attr(fg, bg, false);
            assert_ne!(a & 0x0f, (a >> 4) & 0x0f);
        }
    }
}
