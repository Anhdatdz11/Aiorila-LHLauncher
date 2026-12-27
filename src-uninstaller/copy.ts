import type { Component, ComponentResult, Lang, Preset, Reason, Running } from "./model";

interface Copy {
  title: string;
  scanning: string;
  scanningHint: (size: string) => string;
  scanFailed: string;
  presets: Record<Preset, { name: string; hint: string }>;
  customized: string;
  components: Record<Component, { name: string; hint: string }>;
  nothingFound: string;
  chooseHeading: string;
  previewHeading: string;
  willFree: string;
  files: (n: number) => string;
  pickSomething: string;
  nothingToRemove: string;
  keptHeading: string;
  keptHint: string;
  keptDone: string;
  reasons: Record<Reason, string>;
  registry: string;
  runningNote: (names: string) => string;
  kinds: Record<Running["kind"], string>;
  uninstall: string;
  clean: string;
  cancel: string;
  back: string;
  dataTitle: string;
  dataBody: string;
  dataAck: string;
  dataConfirm: string;
  gameTitle: string;
  gameBody: string;
  gameStop: string;
  stillRunningTitle: string;
  stillRunningBody: string;
  tryAgain: string;
  removing: string;
  stopping: string;
  cancelling: string;
  problems: (n: number) => string;
  doneTitle: string;
  partialTitle: string;
  cancelledTitle: string;
  freed: (size: string) => string;
  cancelledNote: string;
  partialNote: string;
  selfPending: string;
  selfKept: string;
  status: Record<ComponentResult["status"], string>;
  removedDetail: (files: string, size: string) => string;
  leftDetail: (files: string) => string;
  notRemoved: string;
  retry: string;
  saveReport: string;
  openLauncher: string;
  close: string;
  more: (n: number) => string;
  logSaved: string;
  minimize: string;
  otherError: string;
}

const vi: Copy = {
  title: "Gỡ cài đặt Aiorila-LHLauncher",
  scanning: "Đang tìm các file launcher đã cài...",
  scanningHint: (size) => `Đã đối chiếu ${size}. Chưa có gì bị xóa.`,
  scanFailed: "Không đọc được danh sách file. Chưa có gì bị xóa.",
  presets: {
    full: { name: "Toàn bộ", hint: "Mọi thứ launcher đã cài, gồm cả game" },
    launcher: { name: "Launcher", hint: "Giữ game, hồ sơ, save và cấu hình" },
    launcher_data: { name: "Launcher + Dữ liệu", hint: "Giữ game, xóa cả hồ sơ và save" },
    advanced: { name: "Nâng cao", hint: "Tự chọn từng thành phần" },
  },
  customized: "(Tùy chỉnh)",
  components: {
    launcher: { name: "Launcher & Updater", hint: "AiorilaLH.exe, Updater.exe và công cụ đi kèm" },
    backend: { name: "Backend cục bộ", hint: "lh-server và runtime; tự tải lại khi chơi" },
    cache: { name: "Bộ đệm tải xuống", hint: "Phần tải dở và bản cập nhật tạm" },
    temp: { name: "File tạm", hint: "File tạm và dữ liệu web của launcher" },
    shortcuts: { name: "Lối tắt & Registry", hint: "Chỉ những mục do launcher tạo" },
    config: { name: "Cấu hình launcher", hint: "Đường dẫn, ngôn ngữ và tùy chọn" },
    profiles: { name: "Hồ sơ người chơi", hint: "Danh sách hồ sơ và đăng nhập cục bộ" },
    saves: { name: "Save game", hint: "Toàn bộ tiến trình chơi" },
    snapshots: { name: "Bản sao lưu save", hint: "Các snapshot để khôi phục save" },
    logs: { name: "Nhật ký chẩn đoán", hint: "Log của launcher, backend và SDK" },
    game: { name: "Game client", hint: "Chỉ các file do launcher tải về" },
    catalog: { name: "Game catalog", hint: "Dữ liệu catalog đi kèm game" },
    legacy: { name: "Dữ liệu launcher đời cũ", hint: "Hồ sơ, save và cấu hình của com.overfield.launcher" },
    game_data: { name: "Dữ liệu do game tạo", hint: "Ảnh chụp, tùy chọn và log trong LocalLow" },
    game_registry: { name: "Registry của game", hint: "Cài đặt đồ họa và lần đăng nhập gần nhất" },
  },
  nothingFound: "Không có",
  chooseHeading: "Thành phần",
  previewHeading: "Sẽ xóa",
  willFree: "Dự kiến giải phóng",
  files: (n) => `${n.toLocaleString("vi")} file`,
  pickSomething: "Chọn ít nhất một thành phần để xem trước.",
  nothingToRemove: "Các thành phần đã chọn không có file nào trên máy này.",
  keptHeading: "Sẽ giữ lại",
  keptDone: "Đã giữ lại",
  keptHint: "Những mục này không thuộc quyền quản lý của launcher hoặc không xác minh được.",
  reasons: {
    protected_folder: "Thư mục được bảo vệ",
    link: "Liên kết trỏ đi nơi khác",
    unsafe_path: "Đường dẫn không an toàn",
    outside_root: "Nằm ngoài thư mục cho phép",
    modified: "Đã bị sửa, khác bản launcher cài",
    changed_since_preview: "Thay đổi sau khi xem trước",
    not_owned: "Không do launcher tạo",
    external_game: "Game có sẵn của bạn",
    no_record: "Bản cài cũ, chưa có danh sách file",
    protected_profile: "Hồ sơ gốc được bảo vệ",
    other_install: "Thuộc một bản launcher khác",
    official_game: "Game chính thức cũng dùng chung",
    unproven: "Chưa rõ nguồn gốc",
    locked: "Đang bị chương trình khác khóa",
    access_denied: "Windows từ chối quyền xóa",
    io_error: "Lỗi đọc ghi ổ đĩa",
  },
  registry: "Registry",
  runningNote: (names) => `${names} đang chạy và sẽ được đóng trước khi gỡ.`,
  kinds: {
    launcher: "Launcher",
    updater: "Updater",
    backend: "Backend",
    tool: "Công cụ tìm kiếm",
    game: "Game",
  },
  uninstall: "Gỡ cài đặt",
  clean: "Dọn mục đã chọn",
  cancel: "Hủy",
  back: "Quay lại",
  dataTitle: "Xóa vĩnh viễn dữ liệu chơi?",
  dataBody: "Những dữ liệu sau sẽ mất hẳn và không thể khôi phục:",
  dataAck: "Tôi hiểu dữ liệu này không thể khôi phục",
  dataConfirm: "Xóa dữ liệu",
  gameTitle: "Game đang chạy",
  gameBody: "Hãy thoát game để lưu tiến trình, hoặc cho phép Uninstaller đóng game ngay.",
  gameStop: "Đóng game và tiếp tục",
  stillRunningTitle: "Chưa đóng được chương trình",
  stillRunningBody: "Hãy tự đóng các chương trình sau rồi thử lại. Chưa có gì bị xóa.",
  tryAgain: "Thử lại",
  removing: "Đang gỡ",
  stopping: "Đang đóng các chương trình của launcher...",
  cancelling: "Đang dừng ở điểm an toàn...",
  problems: (n) => `${n.toLocaleString("vi")} file chưa xóa được`,
  doneTitle: "Đã gỡ xong",
  partialTitle: "Chưa gỡ hết",
  cancelledTitle: "Đã dừng giữa chừng",
  freed: (size) => `Đã giải phóng ${size}`,
  cancelledNote: "File đã xóa không thể khôi phục. Các mục còn lại vẫn nguyên.",
  partialNote: "Đóng chương trình đang dùng các file dưới đây rồi thử lại.",
  selfPending: "Uninstaller sẽ tự xóa sau khi bạn đóng cửa sổ này.",
  selfKept: "Uninstaller được giữ lại để bạn có thể thử lại.",
  status: {
    removed: "Đã xóa",
    skipped: "Đã bỏ qua",
    failed: "Thất bại",
    already_absent: "Không có sẵn",
  },
  removedDetail: (files, size) => `${files}, ${size}`,
  leftDetail: (files) => `còn ${files}`,
  notRemoved: "Chưa xóa được",
  retry: "Thử lại",
  saveReport: "Lưu báo cáo",
  openLauncher: "Mở launcher",
  close: "Đóng",
  more: (n) => `và ${n.toLocaleString("vi")} mục khác, xem đầy đủ trong báo cáo`,
  logSaved: "Báo cáo đã lưu:",
  minimize: "Thu nhỏ",
  otherError: "Uninstaller gặp lỗi và đã dừng:",
};

const en: Copy = {
  title: "Uninstall Aiorila-LHLauncher",
  scanning: "Finding the files the launcher installed...",
  scanningHint: (size) => `${size} compared. Nothing has been deleted.`,
  scanFailed: "The file list could not be read. Nothing has been deleted.",
  presets: {
    full: { name: "Full", hint: "Everything the launcher installed, game included" },
    launcher: { name: "Launcher", hint: "Keeps the game, profiles, saves and settings" },
    launcher_data: { name: "Launcher + UserData", hint: "Keeps the game, removes profiles and saves" },
    advanced: { name: "Advanced", hint: "Choose each component yourself" },
  },
  customized: "(Customized)",
  components: {
    launcher: { name: "Launcher & Updater", hint: "AiorilaLH.exe, Updater.exe and bundled tools" },
    backend: { name: "Local Backend", hint: "lh-server and its runtime; downloads again when you play" },
    cache: { name: "Download Cache", hint: "Unfinished downloads and staged updates" },
    temp: { name: "Temporary Files", hint: "Temporary files and the launcher's web data" },
    shortcuts: { name: "Shortcuts & Registry", hint: "Only entries the launcher created" },
    config: { name: "Launcher Configuration", hint: "Folders, language and options" },
    profiles: { name: "User Profiles", hint: "Profile list and local sign-ins" },
    saves: { name: "Save Games", hint: "All of your progress" },
    snapshots: { name: "Snapshots", hint: "Backups used to restore saves" },
    logs: { name: "Diagnostic Logs", hint: "Launcher, backend and SDK logs" },
    game: { name: "Game Client", hint: "Only files the launcher downloaded" },
    catalog: { name: "Game Catalog", hint: "Catalog data that comes with the game" },
    legacy: { name: "Legacy Launcher Data", hint: "Profiles, saves and settings of com.overfield.launcher" },
    game_data: { name: "Game-generated UserData", hint: "Screenshots, options and logs in LocalLow" },
    game_registry: { name: "Game Registry", hint: "Graphics settings and last sign-in" },
  },
  nothingFound: "None",
  chooseHeading: "Components",
  previewHeading: "To be removed",
  willFree: "Space to be freed",
  files: (n) => `${n.toLocaleString("en")} ${n === 1 ? "file" : "files"}`,
  pickSomething: "Select at least one component to see a preview.",
  nothingToRemove: "The selected components have no files on this PC.",
  keptHeading: "To be kept",
  keptDone: "Kept",
  keptHint: "The launcher does not own these items, or could not verify them.",
  reasons: {
    protected_folder: "Protected folder",
    link: "Link to another location",
    unsafe_path: "Unsafe path",
    outside_root: "Outside the allowed folder",
    modified: "Changed since the launcher installed it",
    changed_since_preview: "Changed after the preview",
    not_owned: "Not created by the launcher",
    external_game: "Your own copy of the game",
    no_record: "Older install without a file list",
    protected_profile: "Protected base profile",
    other_install: "Belongs to another copy of the launcher",
    official_game: "Shared with the official game",
    unproven: "Origin not proven",
    locked: "In use by another program",
    access_denied: "Windows denied access",
    io_error: "Disk read or write error",
  },
  registry: "Registry",
  runningNote: (names) => `Running now, will be closed first: ${names}.`,
  kinds: {
    launcher: "Launcher",
    updater: "Updater",
    backend: "Backend",
    tool: "Search tool",
    game: "Game",
  },
  uninstall: "Uninstall",
  clean: "Remove selected",
  cancel: "Cancel",
  back: "Back",
  dataTitle: "Permanently delete your play data?",
  dataBody: "The following will be lost and cannot be recovered:",
  dataAck: "I understand this data cannot be recovered",
  dataConfirm: "Delete data",
  gameTitle: "The game is running",
  gameBody: "Exit the game to save your progress, or let the uninstaller close it now.",
  gameStop: "Close game and continue",
  stillRunningTitle: "A program is still open",
  stillRunningBody: "Close these programs yourself, then try again. Nothing has been deleted.",
  tryAgain: "Try again",
  removing: "Removing",
  stopping: "Closing the launcher's programs...",
  cancelling: "Stopping at a safe point...",
  problems: (n) => `${n.toLocaleString("en")} ${n === 1 ? "file" : "files"} could not be removed`,
  doneTitle: "Uninstalled",
  partialTitle: "Not everything was removed",
  cancelledTitle: "Stopped partway",
  freed: (size) => `${size} freed`,
  cancelledNote: "Deleted files cannot be restored. Everything else is untouched.",
  partialNote: "Close the programs using the files below, then try again.",
  selfPending: "The uninstaller deletes itself after you close this window.",
  selfKept: "The uninstaller was kept so you can try again.",
  status: {
    removed: "Removed",
    skipped: "Skipped",
    failed: "Failed",
    already_absent: "Already absent",
  },
  removedDetail: (files, size) => `${files}, ${size}`,
  leftDetail: (files) => `${files} left`,
  notRemoved: "Not removed",
  retry: "Try again",
  saveReport: "Save report",
  openLauncher: "Open launcher",
  close: "Close",
  more: (n) => `and ${n.toLocaleString("en")} more, listed in the report`,
  logSaved: "Report saved:",
  minimize: "Minimize",
  otherError: "The uninstaller ran into an error and stopped:",
};

export const COPY: Record<Lang, Copy> = { vi, en };
