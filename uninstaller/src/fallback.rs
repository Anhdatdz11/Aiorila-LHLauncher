//! Plain message boxes for PCs where WebView2 is missing or broken. Offers only the "Launcher"
//! preset, because that one keeps the game and everything the player made.

use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use crate::engine::{self, Refused, Request};
use crate::inventory::{self, mask, Component, Env};
use crate::{selfclean, shell, write_log};

const LAUNCHER_PRESET: [Component; 5] = [
    Component::Launcher,
    Component::Backend,
    Component::Cache,
    Component::Temp,
    Component::Shortcuts,
];

pub struct Text {
    pub no_profile: &'static str,
    pub already_open: &'static str,
    pub self_left: &'static str,
    nothing: &'static str,
    ask: &'static str,
    will_free: &'static str,
    game_running: &'static str,
    still_running: &'static str,
    done: &'static str,
    partly: &'static str,
}

const VI: Text = Text {
    no_profile: "Không xác định được thư mục người dùng Windows nên không có gì bị xóa.",
    already_open: "Uninstaller đang mở ở một cửa sổ khác.",
    self_left: "Không xóa được file còn lại này vì Windows đang khóa nó. Bạn có thể tự xóa sau:",
    nothing: "Không tìm thấy thành phần nào của launcher để gỡ.",
    ask: "Máy này thiếu WebView2 nên không mở được giao diện đầy đủ.\n\nGỡ launcher, máy chủ cục bộ, bộ đệm, file tạm và lối tắt?\nGame, hồ sơ, save, bản sao lưu, cấu hình và nhật ký được giữ lại.",
    will_free: "Dung lượng sẽ giải phóng:",
    game_running: "Game đang chạy. Hãy đóng game rồi mở lại Uninstaller.",
    still_running: "Launcher hoặc trình cập nhật vẫn đang chạy. Hãy đóng rồi thử lại.",
    done: "Đã gỡ xong. Đã giải phóng:",
    partly: "Chưa gỡ hết. Những file sau vẫn còn:",
};

const EN: Text = Text {
    no_profile: "Windows did not report your user folders, so nothing was removed.",
    already_open: "The uninstaller is already open in another window.",
    self_left: "Windows has this remaining file locked, so it could not be deleted. You can delete it later:",
    nothing: "No launcher components were found.",
    ask: "WebView2 is missing on this PC, so the full window cannot open.\n\nRemove the launcher, local server, cache, temporary files and shortcut?\nThe game, profiles, saves, snapshots, settings and logs are kept.",
    will_free: "Space to be freed:",
    game_running: "The game is running. Close it, then open the uninstaller again.",
    still_running: "The launcher or its updater is still running. Close it and try again.",
    done: "Uninstalled. Space freed:",
    partly: "Not everything was removed. These files are still there:",
};

pub fn text(lang: &str) -> &'static Text {
    if lang == "en" {
        &EN
    } else {
        &VI
    }
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

pub fn run(env: &Env, lang: Option<&str>) -> ExitCode {
    let inv = inventory::scan(env, &|_| {});
    let lang = lang.or(inv.language.as_deref()).unwrap_or("vi").to_string();
    let t = text(&lang);
    let selected = mask(&LAUNCHER_PRESET);
    let (files, bytes) = inv
        .groups()
        .iter()
        .filter(|(bits, ..)| bits & selected != 0)
        .fold((0, 0), |(f, b), (_, files, bytes)| (f + files, b + bytes));
    if files == 0 {
        shell::message(t.nothing, false);
        return ExitCode::SUCCESS;
    }
    if !shell::message(&format!("{}\n\n{} {}", t.ask, t.will_free, mb(bytes)), true) {
        return ExitCode::SUCCESS;
    }
    let request = Request {
        components: LAUNCHER_PRESET.to_vec(),
        confirm_data_loss: false,
        stop_game: false,
    };
    let result = engine::prepare(&inv, &request)
        .and_then(|()| engine::execute(env, &inv, &request, &AtomicBool::new(false), &|_| {}));
    let report = match result {
        Ok(report) => report,
        Err(refused) => {
            let game = matches!(refused, Refused::GameRunning(_));
            shell::message(
                if game {
                    t.game_running
                } else {
                    t.still_running
                },
                false,
            );
            return ExitCode::FAILURE;
        }
    };
    write_log(env, &report, &request.components);
    if report.is_clean() {
        shell::message(&format!("{} {}", t.done, mb(report.freed_bytes)), false);
    } else {
        let left: Vec<&str> = report
            .problems
            .iter()
            .take(15)
            .map(|p| p.path.as_str())
            .collect();
        shell::message(&format!("{}\n\n{}", t.partly, left.join("\n")), false);
    }
    if report.self_pending && selfclean::schedule_self_removal(&lang).is_err() {
        shell::message(t.self_left, false);
    }
    ExitCode::SUCCESS
}
