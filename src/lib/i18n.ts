import type { UiLanguage } from "./launcher-api";

export interface Dictionary {
  textMenu: Record<"cut" | "copy" | "paste" | "selectAll", string>;
  drop: Record<"image" | "zip" | "unsupported" | "busy" | "onlyImages" | "modHere", string>;
  common: {
    loading: string;
    loadFailed: string;
    retry: string;
    close: string;
    dismiss: string;
    minimizeWindow: string;
    closeWindow: string;
    gameActions: string;
    links: string;
    on: string;
    off: string;
    selected: string;
    select: string;
  };
  closing: {
    title: string;
    desc: string;
    stay: string;
    confirm: string;
    working: string;
  };
  nav: {
    home: string;
    accounts: string;
    settings: string;
  };
  home: {
    profileCount: string;
    tipProfiles: string;
    steps: {
      verify_environment: string;
      start_backend: string;
      wait_backend_ready: string;
      spawn_game_client: string;
      monitor_and_shutdown: string;
    };
    updatesTab: string;
    tipsTab: string;
    packageReady: string;
    packageAttention: string;
    selectProfile: string;
    noProfileTitle: string;
    noProfileHint: string;
    noProfileCaption: string;
    localProfileSub: string;
    neverPlayed: string;
    createNewProfile: string;
    autoSignInLabel: string;
    launchingAsPrefix: string;
    autoLoginEnabled: string;
    manualSignIn: string;
    menuVerify: string;
    menuGameSettings: string;
    menuOpenGame: string;
    menuBackupSave: string;
    menuStopGame: string;
    manageProfiles: string;
    drawerSubtitle: string;
    socialWebsite: string;
    socialFacebook: string;
    socialGithubBackend: string;
    socialGithubLauncher: string;
    socialDiscord: string;
    cta: {
      not_installed: string;
      downloading: string;
      installing: string;
      update_available: string;
      ready: string;
      starting_backend: string;
      playing: string;
      corrupted: string;
    };
  };
  errors: {
    unknown: string;
    cancelled: string;
    diskSpace: string;
    diskFull: string;
    portBusy: string;
    portInvalid: string;
    nameTaken: string;
    nameLength: string;
    nameChars: string;
    nameReserved: string;
    profileProtected: string;
    profileMissing: string;
    backupMissing: string;
    serverNotPublished: string;
    serverMissing: string;
    backendFileMissing: string;
    backendFileInvalid: string;
    saveMissing: string;
    saveEmptied: string;
    saveExists: string;
    saveInvalid: string;
    serverRunning: string;
    serverStopped: string;
    closeGame: string;
    busy: string;
    versionSaves: string;
    versionWithdrawn: string;
    versionUnavailable: string;
    versionDamaged: string;
    staleChannel: string;
    launcherTooOld: string;
    modConflict: string;
    modTooLarge: string;
    modMissing: string;
    modInvalid: string;
    feedbackLimit: string;
    feedbackDown: string;
    imageInvalid: string;
    feedbackTooLarge: string;
    feedbackLogTooLarge: string;
    feedbackRequired: string;
    feedbackCode: string;
    updateRollback: string;
    signature: string;
    downloadDamaged: string;
    folderNotEmpty: string;
    folderForbidden: string;
    gameFolder: string;
    oldFolderLeft: string;
    accessDenied: string;
    fileInUse: string;
    fileMissing: string;
    gameDataMissing: string;
    gameStart: string;
    gameStop: string;
    serverStart: string;
    uninstallerMissing: string;
    launcherUpdate: string;
    notPublished: string;
    network: string;
    badChannel: string;
  };
  notices: {
    profileCreated: string;
    saveImported: string;
    renamed: string;
    profileDeleted: string;
    backupSaved: string;
    gameUpdateFound: string;
    gameLatest: string;
    gameReady: string;
    gameMoved: string;
    launcherLatest: string;
    launcherUnpublished: string;
    backendLatest: string;
    backendUnpublished: string;
    rootReady: string;
    stopping: string;
    filesOk: string;
    filesMissing: string;
    backgroundSet: string;
    portNumber: string;
    portsSaved: string;
    logsCopied: string;
    exported: string;
    restored: string;
    gameDirSet: string;
    speedSet: string;
    speedUnlimited: string;
    workersSet: string;
    serverStarted: string;
    serverStopped: string;
    selected: string;
  };
  accounts: {
    title: string;
    subtitle: string;
    createButton: string;
    activeBadge: string;
    protectedBadge: string;
    saveReady: string;
    saveEmpty: string;
    saveMissing: string;
    pickSave: string;
    pickSource: string;
    setActive: string;
    backupSave: string;
    rename: string;
    delete: string;
    lastPlayed: string;
    neverPlayed: string;
    protectedHint: string;
    createModalTitle: string;
    createModalDesc: string;
    displayNameLabel: string;
    displayNamePlaceholder: string;
    chooseAvatar: string;
    saveInitMode: string;
    newSave: string;
    newSaveDesc: string;
    cloneSave: string;
    cloneSaveDesc: string;
    cloneSourceLabel: string;
    cancel: string;
    createConfirm: string;
    renameTitle: string;
    renameConfirm: string;
    deleteTitle: string;
    deleteConfirmText: string;
    deleteButton: string;
    importButton: string;
    importModalTitle: string;
    importModalDesc: string;
    sourceFileLabel: string;
    sourceFilePlaceholder: string;
    chooseFile: string;
    importSafeNote: string;
    importConfirm: string;
  };
  repair: {
    modalTitle: string;
    modalDesc: string;
    selectBtn: string;
    autoFixedPrefix: string;
    notFound: string;
  };
  firstRun: {
    launcherFile: string;
    title: string;
    subtitle: string;
    rootLabel: string;
    browse: string;
    previewTitle: string;
    confirm: string;
    hint: string;
    noteTools: string;
    noteCache: string;
    noteLogs: string;
    noteBackend: string;
    noteSaves: string;
    noteGame: string;
  };
  discovery: {
    downloadGame: string;
    title: string;
    subtitle: string;
    searching: string;
    downloading: string;
    verifying: string;
    needsChoice: string;
    notFound: string;
    stopped: string;
    found: string;
    usingSystemEverything: string;
    usingPortableEverything: string;
    manualLabel: string;
    manualPlaceholder: string;
    browse: string;
    applyNow: string;
    completeBadge: string;
    completeHint: string;
    cancel: string;
    pickCandidate: string;
    notFoundTitle: string;
    retry: string;
    toolOffer: string;
    toolDownload: string;
    toolFailed: string;
  };
  updates: {
    newTag: string;
    latestTag: string;
    pinnedTag: string;
    warningTag: string;
    update: string;
    openVersions: string;
    upToDate: string;
    pinnedTo: string;
    newerExists: string;
    revokedInstalled: string;
    noChangelog: string;
    checkedAt: string;
    offline: string;
    signature: string;
    notChecked: string;
    recheck: string;
    signatureToast: string;
    dialogTitle: string;
    dialogDesc: string;
    changes: string;
    download: string;
    backupNote: string;
    updateAndPlay: string;
    updateNow: string;
    playCurrent: string;
    skip: string;
    later: string;
    updating: string;
    onceADay: string;
    versionsTitle: string;
    versionsDesc: string;
    versionsOffline: string;
    releasesOnGithub: string;
    installed: string;
    latest: string;
    onDisk: string;
    revoked: string;
    retired: string;
    use: string;
    followLatest: string;
    blockedBySession: string;
    switchTitle: string;
    switchDesc: string;
    switchFromDisk: string;
    switchDownload: string;
    switchPinNote: string;
    planning: string;
    saveCompatible: string;
    saveDowngrade: string;
    saveRestore: string;
    saveBlocked: string;
    acceptBlocked: string;
    confirmSwitch: string;
    cancel: string;
    switching: string;
    switched: string;
    pickFile: string;
    ownFile: string;
    backToInstalled: string;
    backToInstalledDone: string;
    fileTitle: string;
    fileDesc: string;
    fileWarning: string;
    useFile: string;
    game: {
      title: string;
      desc: string;
      onlyOne: string;
      planning: string;
      switchTitle: string;
      switchDesc: string;
      download: string;
      switched: string;
    };
  };
  mods: {
    title: string;
    desc: string;
    empty: string;
    install: string;
    installed: string;
    toggle: string;
    remove: string;
    removeDesc: string;
    confirmRemove: string;
    removed: string;
    cancel: string;
    outdated: string;
    conflict: string;
    nextStart: string;
    trust: string;
  };
  updater: {
    checkGameUpdate: string;
    verifyRepairSha256: string;
    moveInstallFolder: string;
    checkLauncherUpdate: string;
    checkUpdateBackend: string;
    speedLimitLabel: string;
    speedLimitHint: string;
    apply: string;
    workersLabel: string;
    pause: string;
    resume: string;
    cancel: string;
    filesUnit: string;
    etaLeft: string;
    eta: { hours: string; minutes: string; seconds: string };
    launcherUpdateReady: string;
    updateLauncherNow: string;
    channelsTitle: string;
    gameChannelLabel: string;
    launcherChannelLabel: string;
    backendChannelLabel: string;
    devShaBypassTitle: string;
    devShaBypassDesc: string;
    phase: {
      idle: string;
      checking: string;
      downloading: string;
      verifying: string;
      applying: string;
      paused: string;
      ready: string;
      error: string;
    };
  };
  settings: {
    noLogs: string;
    noBackups: string;
    imageFiles: string;
    restoreFrom: string;
    restoreInto: string;
    restorePick: string;
    title: string;
    subtitle: string;
    launcherTab: string;
    gameTab: string;
    modsTab: string;
    advancedTab: string;
    aboutTab: string;
    aboutDesc: string;
    advancedToggle: string;
    advancedToggleDesc: string;
    gameDirLabel: string;
    browse: string;
    playBehaviorLabel: string;
    playMinimizeWindow: string;
    playKeepOpen: string;
    saverTitle: string;
    saverDesc: string;
    saverRestart: string;
    saverReopen: string;
    saverPlay: string;
    languageLabel: string;
    autoCheckUpdates: string;
    autoCheckUpdatesDesc: string;
    backgroundLabel: string;
    bgDefault: string;
    bgGradient: string;
    bgCustom: string;
    chooseImage: string;
    advConsoleTitle: string;
    advManualBackendTitle: string;
    advPortsTitle: string;
    advImportTitle: string;
    advFoldersTitle: string;
    advBinariesTitle: string;
    advBackupsTitle: string;
    advSimulatorTitle: string;
    dryRunLabel: string;
    dryRunDesc: string;
    startBackend: string;
    stopBackend: string;
    backendRunning: string;
    backendStopped: string;
    httpPort: string;
    tcpPort: string;
    applyPorts: string;
    portsHint: string;
    portsRunning: string;
    importDirBtn: string;
    openGameDir: string;
    openBackendDir: string;
    openSavesDir: string;
    openLogsDir: string;
    uninstallTitle: string;
    uninstallDesc: string;
    uninstallOpen: string;
    createManualBackup: string;
    restoreBackup: string;
    restoreConfirmTitle: string;
    restoreConfirmDesc: string;
    restoreTargetLabel: string;
    copyLogs: string;
    exportLogs: string;
    clearLogs: string;
  };
  feedback: {
    mine: {
      newTab: string;
      listTab: string;
      knownTab: string;
      knownIntro: string;
      knownEmpty: string;
      reportedByYou: string;
      intro: string;
      empty: string;
      loading: string;
      offline: string;
      signature: string;
      yourReport: string;
      codeOnly: string;
      sentOn: string;
      stillHappening: string;
      addInfo: string;
      followUp: string;
      followUpLine: string;
      followUpHint: string;
      followUpRequired: string;
      update: string;
      addCodeLabel: string;
      addCodePlaceholder: string;
      addCode: string;
      addCodeError: string;
      states: {
        received: string;
        confirmed: string;
        fixed_here: string;
        update_needed: string;
        need_info: string;
        not_a_bug: string;
      };
    };
    openButton: string;
    modalTitle: string;
    modalDesc: string;
    categoryLabel: string;
    categories: {
      bug: string;
      crash: string;
      performance: string;
      gameplay: string;
      suggestion: string;
      other: string;
    };
    categoryHints: {
      bug: string;
      crash: string;
      performance: string;
      gameplay: string;
      suggestion: string;
      other: string;
    };
    categoryFirst: string;
    imagesWaiting: string;
    questionPlaceholder: string;
    suggestionPlaceholder: string;
    titleLabel: string;
    titlePlaceholder: string;
    descriptionLabel: string;
    descriptionPlaceholder: string;
    stepsLabel: string;
    stepsPlaceholder: string;
    expectedLabel: string;
    expectedPlaceholder: string;
    attachmentsLabel: string;
    dropzoneHint: string;
    dropzoneSub: string;
    pickImages: string;
    removeImage: string;
    diagnosticsTitle: string;
    includeLauncherLog: string;
    includeBackendLog: string;
    includeSystemInfo: string;
    privacyNote: string;
    versionsTitle: string;
    previewToggleShow: string;
    previewToggleHide: string;
    previewLoading: string;
    previewEmpty: string;
    uploadingLabel: string;
    submitButton: string;
    retryDispatchButton: string;
    cancelButton: string;
    closeButton: string;
    sendAnotherButton: string;
    savedDispatchedTitle: string;
    savedDispatchedDesc: string;
    savedPendingTitle: string;
    savedPendingDesc: string;
    feedbackIdLabel: string;
    errorRequired: string;
    errorTooManyImages: string;
    errorImageTooLarge: string;
    errorInvalidImage: string;
    errorTotalTooLarge: string;
    errorCancelled: string;
    labelLauncher: string;
    labelGame: string;
    labelBackend: string;
    labelChannel: string;
    labelLanguage: string;
  };
}

const vi: Dictionary = {
  textMenu: { cut: "Cắt", copy: "Sao chép", paste: "Dán", selectAll: "Chọn tất cả" },
  drop: {
    image: "Thả ảnh vào đây để gửi kèm phản hồi",
    zip: "Thả để mở mục Mod",
    unsupported: "Launcher chỉ nhận ảnh PNG, JPEG hoặc WebP",
    busy: "Hãy đóng cửa sổ đang mở rồi thả lại",
    onlyImages: "Chỉ ảnh được thêm vào phản hồi, các tệp khác bị bỏ qua.",
    modHere: "Tệp ZIP là mod. Trong mục Mod, bấm nút thêm rồi chọn tệp đó.",
  },
  common: {
    loading: "Đang mở Launcher...",
    loadFailed: "Không đọc được dữ liệu của Launcher.",
    retry: "Thử lại",
    close: "Đóng",
    dismiss: "Ẩn thông báo",
    minimizeWindow: "Thu nhỏ cửa sổ",
    closeWindow: "Đóng cửa sổ",
    gameActions: "Thao tác với game",
    links: "Cộng đồng và mã nguồn",
    on: "Đang bật",
    off: "Đang tắt",
    selected: "Đang dùng",
    select: "Chọn",
  },
  closing: {
    title: "Game đang chạy",
    desc: "Đóng Launcher sẽ tắt máy chủ trên máy bạn, nên game cũng phải thoát. Tiến trình được lưu trước khi đóng.",
    stay: "Ở lại",
    confirm: "Thoát game và đóng",
    working: "Đang lưu và đóng...",
  },
  nav: {
    home: "Trang chủ",
    accounts: "Tài khoản",
    settings: "Cài đặt",
  },
  home: {
    profileCount: "{count} hồ sơ",
    tipProfiles: "Nhấn vào tên hồ sơ ở góc trên bên phải hoặc dưới nút Vào Game để đổi hồ sơ hay tắt tự động đăng nhập.",
    steps: {
      verify_environment: "Kiểm tra game và save",
      start_backend: "Mở máy chủ trên máy bạn",
      wait_backend_ready: "Chờ máy chủ sẵn sàng",
      spawn_game_client: "Mở game",
      monitor_and_shutdown: "Đang chơi",
    },
    updatesTab: "Cập nhật",
    tipsTab: "Mẹo chơi",
    packageReady: "Gói trò chơi sẵn sàng",
    packageAttention: "Cần kiểm tra / cập nhật",
    selectProfile: "Chọn hồ sơ chơi",
    noProfileTitle: "Chưa có hồ sơ nào",
    noProfileHint: "Tạo hồ sơ mới hoặc nhập save có sẵn để bắt đầu chơi.",
    noProfileCaption: "Chưa có hồ sơ · Tạo hồ sơ để vào game",
    localProfileSub: "Hồ sơ cục bộ · Chơi gần nhất",
    neverPlayed: "Chưa từng vào game",
    createNewProfile: "+ Tạo hồ sơ mới",
    autoSignInLabel: "Tự động đăng nhập vào game",
    launchingAsPrefix: "Vào game với",
    autoLoginEnabled: "Tự động đăng nhập đang bật",
    manualSignIn: "Đăng nhập thủ công (trong game)",
    menuVerify: "Kiểm tra nhanh file game",
    menuGameSettings: "Cài đặt game",
    menuOpenGame: "Mở thư mục game",
    menuBackupSave: "Sao lưu save ngay",
    menuStopGame: "Dừng game an toàn",
    manageProfiles: "Quản lý hồ sơ",
    drawerSubtitle:
      "Chọn hồ sơ cục bộ để vào game. Thiết lập tại đây dùng cho phiên chơi OverField.",
    socialWebsite: "Website chính thức (aiorila.com)",
    socialFacebook: "Facebook Group",
    socialGithubBackend: "GitHub Backend (OverField-LH)",
    socialGithubLauncher: "GitHub Launcher (Aiorila-LHLauncher)",
    socialDiscord: "Discord Cộng đồng",
    cta: {
      not_installed: "Cài đặt",
      downloading: "Đang tải...",
      installing: "Đang cài đặt...",
      update_available: "Cập nhật",
      ready: "VÀO GAME",
      starting_backend: "Đang khởi động...",
      playing: "Đang chơi",
      corrupted: "Sửa lỗi",
    },
  },
  errors: {
    unknown: "Có lỗi xảy ra. Hãy thử lại. Nếu vẫn bị, hãy bấm Gửi phản hồi và đính kèm nhật ký Launcher.",
    cancelled: "Đã hủy.",
    diskSpace: "Ổ đĩa không đủ chỗ trống: cần {need} GB, còn {free} GB.",
    diskFull: "Ổ đĩa đã đầy. Hãy dọn bớt rồi thử lại.",
    portBusy: "Launcher không mở được cổng nào, kể cả cổng {1}. Hãy kiểm tra phần mềm bảo mật hoặc khởi động lại máy.",
    portInvalid: "Số cổng không hợp lệ. Hãy dùng các số khác nhau, từ 1024 đến 65535.",
    nameTaken: "Đã có hồ sơ dùng tên này.",
    nameLength: "Tên phải dài từ 2 đến 32 ký tự.",
    nameChars: "Tên không được chứa các ký tự \\ / : * ? \" < > |",
    nameReserved: "Tên này đã được dành riêng. Hãy chọn tên khác.",
    profileProtected: "Hồ sơ này được bảo vệ nên không thể sửa hoặc xóa.",
    profileMissing: "Không tìm thấy hồ sơ này. Hãy mở lại Launcher.",
    backupMissing: "Bản sao lưu này không còn hoặc đã hỏng.",
    serverNotPublished: "Máy chủ game chưa được phát hành để tải. Hãy thử lại sau.",
    serverMissing: "Chưa cài máy chủ game. Vào Cài đặt game, bấm Kiểm tra cập nhật Backend.",
    backendFileMissing: "Không thấy tệp Backend bạn đã chọn. Vào Cài đặt game, chọn lại tệp hoặc bấm Về bản đã cài.",
    backendFileInvalid: "Tệp này không phải Backend của OverField (lh-server.exe).",
    saveMissing: "Không tìm thấy file save của hồ sơ này.",
    saveEmptied: "File save của hồ sơ này bị rỗng. Launcher giữ nguyên nó và không tạo nhân vật mới đè lên. Hãy khôi phục một bản sao lưu.",
    saveExists: "Đã có file save trùng tên. Hãy chọn tên hồ sơ khác.",
    saveInvalid: "Không đọc được file này. Hãy chọn đúng file save của OverField.",
    serverRunning: "Máy chủ game đang chạy rồi.",
    serverStopped: "Máy chủ game chưa chạy.",
    closeGame: "Hãy thoát game rồi thử lại.",
    busy: "Launcher đang bận việc khác. Đợi xong rồi thử lại.",
    versionSaves: "Bản này không mở được save của bạn nên không được cài. Save vẫn an toàn.",
    versionWithdrawn: "Bản này đã bị thu hồi. Hãy chọn bản khác.",
    versionUnavailable: "Hiện không tải được bản này. Hãy chọn bản khác hoặc thử lại sau.",
    versionDamaged: "Bản lưu trên máy bị thiếu hoặc hỏng. Hãy chọn bản khác.",
    staleChannel: "Máy chủ đang gửi thông tin cập nhật cũ nên Launcher không cài. Hãy thử lại sau.",
    launcherTooOld: "Cần Launcher mới hơn. Hãy cập nhật Launcher trước.",
    modConflict: "Mod này sửa cùng file với {1}. Hãy tắt mod đó trước.",
    modTooLarge: "Mod này quá lớn.",
    modMissing: "Mod này không còn được cài.",
    modInvalid: "File này không phải mod hợp lệ hoặc đã hỏng.",
    feedbackLimit: "Bạn gửi hơi nhiều. Hãy thử lại sau {1} giây.",
    feedbackDown: "Chưa gửi được phản hồi. Nội dung vẫn còn đây, hãy thử lại sau ít phút.",
    imageInvalid: "Có ảnh không dùng được. Hãy dùng tối đa 3 ảnh PNG, JPEG hoặc WebP, mỗi ảnh dưới 5 MB.",
    feedbackTooLarge: "Phản hồi quá lớn. Hãy bớt ảnh.",
    feedbackLogTooLarge: "Nhật ký quá lớn để gửi. Hãy bỏ chọn nhật ký rồi gửi lại.",
    feedbackRequired: "Hãy điền tiêu đề và mô tả, không quá dài.",
    feedbackCode: "Mã phản hồi không đúng.",
    updateRollback: "Cập nhật bị gián đoạn. Bản sao lưu vẫn còn. Hãy khởi động lại máy rồi mở lại Launcher.",
    signature: "File tải về không đúng chữ ký của tác giả nên đã bị từ chối. Hãy thử lại sau.",
    downloadDamaged: "File tải về bị thiếu hoặc hỏng. Hãy thử lại.",
    folderNotEmpty: "Thư mục này đã có file. Hãy chọn thư mục mới hoặc thư mục trống.",
    folderForbidden: "Không dùng được thư mục này. Hãy chọn thư mục khác.",
    gameFolder: "Không thấy game trong thư mục này. Hãy chọn đúng thư mục cài game.",
    oldFolderLeft: "Đã chuyển game xong, nhưng chưa xóa được thư mục cũ. Bạn có thể tự xóa nó.",
    accessDenied: "Windows không cho Launcher mở file. Kiểm tra phần mềm diệt virus hoặc chọn thư mục khác.",
    fileInUse: "Có file đang bị chương trình khác dùng. Hãy đóng chương trình đó rồi thử lại.",
    fileMissing: "Thiếu một file cần dùng. Hãy bấm Kiểm tra và sửa file game.",
    gameDataMissing: "Thiếu dữ liệu game. Hãy bấm Cập nhật để tải phần còn thiếu.",
    gameStop: "Game chưa đóng xong nên Launcher vẫn mở. Hãy thoát game rồi đóng lại.",
    gameStart: "Không mở được game. Hãy bấm Kiểm tra và sửa file game rồi thử lại.",
    serverStart: "Máy chủ game không khởi động được. Hãy thử lại. Nếu vẫn bị, hãy khởi động lại máy.",
    uninstallerMissing: "Không mở được trình gỡ cài đặt.",
    launcherUpdate: "Chưa cập nhật được Launcher. Hãy bấm Kiểm tra cập nhật Launcher rồi thử lại.",
    notPublished: "Trên máy chủ chưa có nội dung này. Hãy thử lại sau.",
    network: "Không kết nối được máy chủ. Kiểm tra mạng rồi thử lại.",
    badChannel: "Thông tin cập nhật trên máy chủ đang có lỗi. Hãy thử lại sau.",
  },
  notices: {
    profileCreated: "Đã tạo hồ sơ {name}.",
    saveImported: "Đã nhập save vào hồ sơ {name}.",
    renamed: "Đã đổi tên thành {name}.",
    profileDeleted: "Đã xóa hồ sơ.",
    backupSaved: "Đã sao lưu save: {name}",
    gameUpdateFound: "Có bản game {version}, cần tải {count} file.",
    gameLatest: "Game đã là bản mới nhất ({version}).",
    gameReady: "Game đã sẵn sàng ({version}).",
    gameMoved: "Đã chuyển game đến {path}",
    launcherLatest: "Launcher đã là bản mới nhất (v{version}).",
    launcherUnpublished: "Chưa có bản cập nhật Launcher nào được phát hành.",
    backendLatest: "Backend đã là bản mới nhất ({version}).",
    backendUnpublished: "Chưa có bản cập nhật Backend nào được phát hành.",
    rootReady: "Đã tạo thư mục cài đặt tại {path}",
    stopping: "Đang dừng game.",
    filesOk: "File game đầy đủ.",
    filesMissing: "Thư mục này thiếu file game. Hãy bấm Kiểm tra và sửa file game.",
    backgroundSet: "Đã đổi ảnh nền.",
    portNumber: "Cổng phải là số.",
    portsSaved: "Đã lưu cổng HTTP {http}, TCP {tcp}.",
    logsCopied: "Đã sao chép nhật ký.",
    exported: "Đã xuất ra {path}",
    restored: "Đã khôi phục {name}",
    gameDirSet: "Đã đổi thư mục game.",
    speedSet: "Giới hạn tốc độ tải: {value} MB/s",
    speedUnlimited: "Không giới hạn tốc độ tải.",
    workersSet: "Số luồng tải: {value}",
    serverStarted: "Đã bật máy chủ game.",
    serverStopped: "Đã tắt máy chủ game.",
    selected: "Đã chọn {name}",
  },
  accounts: {
    title: "Quản lý tài khoản",
    subtitle: "Mỗi hồ sơ là một tiến trình chơi riêng. Chọn hồ sơ, chơi từ đầu hoặc sao chép tiến trình cũ.",
    createButton: "Tạo hồ sơ",
    activeBadge: "Đang chọn",
    protectedBadge: "Được bảo vệ",
    saveReady: "Save sẵn sàng",
    saveEmpty: "Chưa chơi",
    saveMissing: "Mất file save",
    pickSave: "Hãy chọn file save.",
    pickSource: "Hãy chọn hồ sơ để sao chép.",
    setActive: "Chọn làm mặc định",
    backupSave: "Sao lưu save",
    rename: "Đổi tên",
    delete: "Xóa",
    lastPlayed: "Chơi gần nhất",
    neverPlayed: "Chưa có lượt chơi",
    protectedHint: "Hồ sơ này được bảo vệ. Bạn chỉ có thể sao lưu hoặc sao chép.",
    createModalTitle: "Tạo hồ sơ mới",
    createModalDesc: "Đặt tên, chọn ảnh rồi chọn cách bắt đầu.",
    displayNameLabel: "Tên hồ sơ",
    displayNamePlaceholder: "Ví dụ: RotaExplorer",
    chooseAvatar: "Chọn ảnh đại diện",
    saveInitMode: "Bạn muốn bắt đầu thế nào?",
    newSave: "Chơi từ đầu",
    newSaveDesc: "Nhân vật mới, bắt đầu từ đầu game.",
    cloneSave: "Sao chép tiến trình cũ",
    cloneSaveDesc: "Chơi tiếp từ một hồ sơ có sẵn. Hồ sơ cũ giữ nguyên.",
    cloneSourceLabel: "Sao chép từ hồ sơ",
    cancel: "Hủy",
    createConfirm: "Tạo hồ sơ",
    renameTitle: "Đổi tên hiển thị",
    renameConfirm: "Lưu tên mới",
    deleteTitle: "Xóa hồ sơ",
    deleteConfirmText: "Hồ sơ và toàn bộ tiến trình chơi của nó sẽ bị xóa khỏi máy này. Bạn có chắc không?",
    deleteButton: "Xóa hồ sơ",
    importButton: "Nhập save có sẵn",
    importModalTitle: "Nhập save có sẵn",
    importModalDesc: "Chọn file save trên máy để tạo hồ sơ mới từ tiến trình đó.",
    sourceFileLabel: "File save",
    sourceFilePlaceholder: "Chọn file save (.sqlite3)",
    chooseFile: "Chọn tệp",
    importSafeNote: "File gốc được giữ nguyên. Launcher chỉ sao chép nó.",
    importConfirm: "Nhập save",
  },
  repair: {
    modalTitle: "Chọn thư mục game",
    modalDesc: "Tìm thấy nhiều bản game trên máy. Hãy chọn bản bạn muốn chơi.",
    selectBtn: "Sử dụng bản này",
    autoFixedPrefix: "Đã chọn thư mục game:",
    notFound: "Không tìm thấy game trên máy.",
  },
  firstRun: {
    launcherFile: "Launcher",
    title: "Chọn nơi cài đặt",
    subtitle: "Launcher, game và save sẽ nằm trong thư mục này.",
    rootLabel: "Thư mục cài đặt",
    browse: "Chọn thư mục",
    previewTitle: "Các thư mục sẽ được tạo",
    confirm: "Tạo và tiếp tục",
    hint: "Save bạn đang có không bị ảnh hưởng.",
    noteTools: "Công cụ cập nhật",
    noteCache: "File tải tạm và bản sao lưu",
    noteLogs: "Nhật ký",
    noteBackend: "Máy chủ game",
    noteSaves: "Save của bạn",
    noteGame: "Game",
  },
  discovery: {
    downloadGame: "Tải lại game",
    title: "Đang tìm thư mục game OverField",
    subtitle: "Launcher đang tự tìm game trên máy. Nếu bạn biết game ở đâu, hãy chọn thư mục bên dưới.",
    searching: "Đang tìm game trên máy",
    downloading: "Đang tải công cụ tìm kiếm",
    verifying: "Đang kiểm tra thư mục tìm thấy",
    needsChoice: "Tìm thấy nhiều bản game. Hãy chọn một bản.",
    notFound: "Không tìm thấy game. Hãy chọn thư mục game bên dưới.",
    stopped: "Đã dừng tìm.",
    found: "Tìm thấy game",
    usingSystemEverything: "Dùng Everything có sẵn trên máy",
    usingPortableEverything: "Everything Portable",
    manualLabel: "Hoặc dán / chọn đường dẫn game ngay",
    manualPlaceholder: "Ví dụ: E:\\OverField\\Client",
    browse: "Chọn",
    applyNow: "Áp dụng ngay",
    completeBadge: "Hoàn tất!",
    completeHint: "Đã tìm thấy game. Cửa sổ sẽ tự đóng.",
    cancel: "Hủy & Đóng",
    pickCandidate: "Sử dụng bản này",
    notFoundTitle: "Chưa tìm thấy tự động",
    retry: "Quét lại",
    toolOffer: "Để tìm kỹ hơn, Launcher cần tải công cụ Everything (khoảng 2 MB) từ voidtools.com và GitHub. Launcher chỉ chạy đúng tệp gốc của hãng và tắt nó khi tìm xong. Nếu không muốn tải, hãy chọn thư mục game bên dưới.",
    toolDownload: "Tải và tìm kỹ hơn",
    toolFailed: "Không tải được công cụ, hoặc tệp tải về không đúng bản gốc nên Launcher đã bỏ.",
  },
  updates: {
    newTag: "Mới",
    latestTag: "Mới nhất",
    pinnedTag: "Đã ghim",
    warningTag: "Cảnh báo",
    update: "Cập nhật",
    openVersions: "Đổi phiên bản",
    upToDate: "Bạn đang dùng bản mới nhất",
    pinnedTo: "Đang giữ {version}",
    newerExists: "Đã có bản {version}",
    revokedInstalled: "Bản đang cài đã bị thu hồi, hãy đổi sang bản khác",
    noChangelog: "Bản này chưa có danh sách thay đổi.",
    checkedAt: "Đã kiểm tra lúc {time}",
    offline: "Mất kết nối, vẫn chơi được",
    signature: "Đã từ chối một bản cập nhật sai chữ ký",
    notChecked: "Chưa kiểm tra cập nhật",
    recheck: "Kiểm tra lại",
    signatureToast:
      "Bản cập nhật trên máy chủ có chữ ký không hợp lệ nên đã bị từ chối. Game vẫn chạy bằng bản đang cài.",
    dialogTitle: "Có bản Backend mới",
    dialogDesc: "{from} → {to}",
    changes: "Thay đổi trong bản này",
    download: "Dung lượng tải: {size}",
    backupNote: "Launcher sẽ sao lưu tất cả save trước khi cập nhật.",
    updateAndPlay: "Cập nhật và chơi",
    updateNow: "Cập nhật ngay",
    playCurrent: "Chơi bản hiện tại",
    skip: "Bỏ qua bản này",
    later: "Để sau",
    updating: "Đang cập nhật",
    onceADay: "Launcher chỉ hỏi một lần mỗi ngày. Bạn luôn có thể cập nhật từ thẻ Cập nhật.",
    versionsTitle: "Phiên bản Backend",
    versionsDesc:
      "Chọn bản cũ để quay lại khi bản mới có lỗi. Launcher sẽ giữ bản bạn chọn cho đến khi bạn đổi lại.",
    releasesOnGithub: "Các bản phát hành trên GitHub",
    versionsOffline: "Không kết nối được máy chủ, chỉ hiện các bản có sẵn trên máy.",
    installed: "Đang dùng",
    latest: "Mới nhất",
    onDisk: "Có sẵn trên máy",
    revoked: "Đã thu hồi",
    retired: "Không còn khả dụng",
    use: "Dùng bản này",
    followLatest: "Dùng bản mới nhất",
    blockedBySession: "Hãy đóng game và chờ tải xong trước khi đổi phiên bản.",
    switchTitle: "Đổi sang Backend {version}",
    switchDesc: "Tất cả save được sao lưu trước khi đổi.",
    switchFromDisk: "Có sẵn trên máy, không cần tải.",
    switchDownload: "Cần tải {size}.",
    switchPinNote: "Launcher sẽ giữ bản này và không hỏi cập nhật nữa.",
    planning: "Đang kiểm tra save",
    saveCompatible: "Dùng được ngay",
    saveDowngrade: "Được chuyển về định dạng cũ, giữ nguyên tiến độ",
    saveRestore: "Bản này không mở được. Sẽ khôi phục bản sao lưu lúc {time}",
    saveBlocked: "Bản này không mở được và không có bản sao lưu phù hợp",
    acceptBlocked:
      "Mình hiểu: các save có cảnh báo sẽ quay về bản sao lưu cũ hoặc không chơi được ở bản này. Save hiện tại vẫn được sao lưu.",
    confirmSwitch: "Đổi phiên bản",
    cancel: "Hủy",
    switching: "Đang đổi phiên bản",
    switched: "Đang dùng Backend {version}",
    pickFile: "Chọn tệp khác trên máy",
    ownFile: "Tệp bạn tự chọn",
    backToInstalled: "Về bản đã cài",
    backToInstalledDone: "Đã quay về Backend đã cài",
    fileTitle: "Dùng tệp Backend này?",
    fileDesc:
      "Tất cả save được sao lưu trước khi đổi. Launcher dùng tệp này và không hỏi cập nhật nữa, cho đến khi bạn đổi lại.",
    fileWarning:
      "Launcher không kiểm tra được nguồn gốc của tệp, nên chỉ dùng tệp bạn tin tưởng. Nếu tệp cũ hơn save, save có thể không mở được cho đến khi bạn quay về bản mới.",
    useFile: "Dùng tệp này",
    game: {
      title: "Phiên bản Game",
      desc: "Quay về bản game cũ khi bản mới có lỗi. Launcher sẽ giữ bản bạn chọn cho đến khi bạn đổi lại.",
      onlyOne: "Hiện chỉ có một bản game.",
      planning: "Đang tính dung lượng cần tải",
      switchTitle: "Đổi sang Game {version}",
      switchDesc: "Save và các file bạn tự thêm, như mod, được giữ nguyên. File gốc của game đã bị sửa sẽ được thay lại.",
      download: "Cần tải khoảng {size} ({files} file).",
      switched: "Đang dùng Game {version}",
    },
  },
  mods: {
    title: "Mod",
    desc: "Mod chỉ được đưa vào khi game chạy. Thoát game thì file gốc được trả lại.",
    empty: "Chưa có mod nào.",
    install: "Cài mod từ file ZIP",
    installed: "Đã cài mod",
    toggle: "Bật hoặc tắt {name}",
    remove: "Gỡ {name}",
    removeDesc: "Mod sẽ bị xóa khỏi Launcher. Save không bị ảnh hưởng.",
    confirmRemove: "Gỡ mod",
    removed: "Đã gỡ mod",
    cancel: "Hủy",
    outdated: "Mod này làm cho bản game khác nên không dùng được. Hãy tìm bản mod mới hơn.",
    conflict: "Sửa cùng file với {mods}. Tắt mod đó trước khi bật mod này.",
    nextStart: "Game đang chạy. Thay đổi có hiệu lực từ lần vào game sau.",
    trust: "Chỉ cài mod từ người bạn tin tưởng.",
  },
  updater: {
    checkGameUpdate: "Kiểm tra cập nhật Game",
    verifyRepairSha256: "Kiểm tra và sửa file game",
    moveInstallFolder: "Chuyển thư mục cài đặt",
    checkLauncherUpdate: "Kiểm tra cập nhật Launcher",
    checkUpdateBackend: "Kiểm tra cập nhật Backend",
    speedLimitLabel: "Giới hạn tốc độ tải (MB/s)",
    speedLimitHint: "Tốc độ tải bằng 0 nghĩa là không giới hạn.",
    apply: "Áp dụng",
    workersLabel: "Số luồng tải song song",
    pause: "Tạm dừng",
    resume: "Tiếp tục",
    cancel: "Hủy",
    filesUnit: "tệp",
    etaLeft: "Còn {time}",
    eta: { hours: "giờ", minutes: "phút", seconds: "giây" },
    launcherUpdateReady: "Có bản cập nhật Launcher mới",
    updateLauncherNow: "Cập nhật Launcher",
    channelsTitle: "Tải và cập nhật",
    gameChannelLabel: "Game Channel URL",
    launcherChannelLabel: "Launcher Channel URL",
    backendChannelLabel: "Backend Channel URL (lh-server.exe)",
    devShaBypassTitle: "Bỏ qua SHA-256 (Dev Only)",
    devShaBypassDesc:
      "Chỉ tồn tại trong bản build --features dev-bypass. Tuyệt đối không dùng cho bản phát hành.",
    phase: {
      idle: "Sẵn sàng",
      checking: "Đang kiểm tra",
      downloading: "Đang tải",
      verifying: "Đang xác minh",
      applying: "Đang áp dụng",
      paused: "Đã tạm dừng",
      ready: "Sẵn sàng",
      error: "Lỗi cập nhật",
    },
  },
  settings: {
    noLogs: "Chưa có log.",
    noBackups: "Chưa có bản sao lưu nào.",
    imageFiles: "Hình ảnh",
    restoreFrom: "Bản sao lưu của {name}",
    restoreInto: "sẽ ghi đè {name} (UID {uid})",
    restorePick: "Chọn hồ sơ nhận dữ liệu",
    title: "Cài đặt Launcher",
    subtitle: "Tùy chỉnh trải nghiệm khởi chạy game hoặc mở công cụ nâng cao cho nhà phát triển.",
    launcherTab: "Cài đặt trình khởi chạy",
    gameTab: "Cài đặt game & Cập nhật",
    modsTab: "Mod",
    advancedTab: "Nâng cao (Dev)",
    aboutTab: "Giới thiệu",
    aboutDesc: "Launcher cho dự án bảo tồn OverField. Mọi bản cập nhật đều được kiểm tra trước khi cài.",
    advancedToggle: "Chế độ nâng cao / Dev",
    advancedToggleDesc:
      "Mở bảng điều khiển lh-server, cấu hình port, import game và khôi phục bản sao lưu.",
    gameDirLabel: "Thư mục cài đặt Game",
    browse: "Chọn thư mục",
    playBehaviorLabel: "Hành vi sau khi bấm Vào Game",
    playMinimizeWindow: "Thu nhỏ cửa sổ Launcher",
    playKeepOpen: "Giữ nguyên cửa sổ Launcher",
    saverTitle: "Chế độ tiết kiệm RAM",
    saverDesc: "Tắt hiệu ứng động và không dùng card đồ hoạ để vẽ Launcher. Khi vào game, cửa sổ Launcher được giải phóng hẳn và thu về biểu tượng cạnh đồng hồ, rồi tự mở lại khi thoát game.",
    saverRestart: "Mở lại cửa sổ để áp dụng hết. Launcher và game không bị tắt.",
    saverReopen: "Mở lại cửa sổ",
    saverPlay: "Chế độ tiết kiệm RAM đang bật: cửa sổ được giải phóng khi vào game.",
    languageLabel: "Ngôn ngữ giao diện",
    autoCheckUpdates: "Tự động kiểm tra cập nhật",
    autoCheckUpdatesDesc: "Xem có bản Launcher hoặc Backend mới khi mở Launcher, và hỏi trước khi chơi.",
    backgroundLabel: "Hình nền màn hình chính",
    bgDefault: "Key Art mặc định",
    bgGradient: "Gradient tối giản",
    bgCustom: "Ảnh tùy chọn",
    chooseImage: "Chọn ảnh nền",
    advConsoleTitle: "Backend Console & Logs",
    advManualBackendTitle: "Điều khiển lh-server thủ công",
    advPortsTitle: "Cấu hình Port kết nối",
    advImportTitle: "Import thư mục Game sẵn có",
    advFoldersTitle: "Mở nhanh thư mục hệ thống",
    advBinariesTitle: "Phiên bản Binary lh-server",
    advBackupsTitle: "Sao lưu & Khôi phục Save Data",
    advSimulatorTitle: "Mô phỏng nhanh 8 trạng thái nút Play",
    dryRunLabel: "Chế độ Dry-Run (Mock Orchestrator)",
    dryRunDesc:
      "Giả lập vòng đời 5 bước & các trạng thái mà không chạm vào binary lh-server đang build.",
    startBackend: "Khởi động Backend",
    stopBackend: "Dừng Backend",
    backendRunning: "Đang chạy",
    backendStopped: "Đã dừng",
    httpPort: "HTTP Port",
    tcpPort: "TCP Gateway Port",
    applyPorts: "Cập nhật Port",
    portsHint: "Cổng ưu tiên. Nếu có chương trình khác đang dùng, Launcher tự chuyển sang cổng trống cho lần chơi đó.",
    portsRunning: "Đang chạy ở HTTP {http}, TCP {tcp}.",
    importDirBtn: "Chọn & Kiểm tra Game",
    openGameDir: "Thư mục Game",
    openBackendDir: "Thư mục Backend",
    openSavesDir: "Thư mục Save",
    openLogsDir: "Thư mục Logs",
    uninstallTitle: "Gỡ cài đặt",
    uninstallDesc: "Gỡ launcher, hoặc chỉ dọn bộ đệm, backend, game hay log. Bạn xem trước mọi thứ sẽ xóa rồi mới xác nhận.",
    uninstallOpen: "Mở trình gỡ cài đặt",
    createManualBackup: "Tạo bản sao lưu",
    restoreBackup: "Khôi phục",
    restoreConfirmTitle: "Xác nhận khôi phục Save",
    restoreConfirmDesc:
      "Save hiện tại của hồ sơ bạn chọn sẽ bị thay bằng bản sao lưu này.",
    restoreTargetLabel: "Hồ sơ nhận dữ liệu",
    copyLogs: "Sao chép",
    exportLogs: "Xuất file .log",
    clearLogs: "Xóa log",
  },
  feedback: {
    mine: {
      newTab: "Gửi mới",
      listTab: "Lỗi đã gửi",
      knownTab: "Lỗi đã biết",
      knownIntro:
        "Các lỗi đã được tác giả xem qua và viết lại. Trạng thái được so với phiên bản đang cài trên máy bạn.",
      knownEmpty: "Chưa có lỗi nào được công bố.",
      reportedByYou: "Bạn cũng đã báo",
      intro: "Chỉ bạn thấy danh sách này. Trạng thái được so với phiên bản đang cài trên máy bạn.",
      empty: "Chưa có phản hồi nào được lưu trên máy này.",
      loading: "Đang tải trạng thái",
      offline: "Không kết nối được máy chủ. Đang hiện trạng thái của lần kiểm tra trước.",
      signature: "Danh sách lỗi trên máy chủ sai chữ ký nên đã bị từ chối. Đang hiện trạng thái cũ.",
      yourReport: "Bạn đã viết",
      codeOnly: "Phản hồi thêm bằng mã",
      sentOn: "Gửi ngày {date}",
      stillHappening: "Vẫn còn lỗi",
      addInfo: "Bổ sung thông tin",
      followUp: "Gửi tiếp cho {id}",
      followUpLine: "[Tiếp theo phản hồi {id}]",
      followUpHint: "Viết thêm điều mới: lỗi xảy ra lúc nào, bạn đã làm gì, có thay đổi gì không...",
      followUpRequired: "Hãy viết thêm thông tin trước khi gửi.",
      update: "Cập nhật",
      addCodeLabel: "Có mã phản hồi cũ?",
      addCodePlaceholder: "fb-...",
      addCode: "Thêm",
      addCodeError: "Mã phản hồi không đúng.",
      states: {
        received: "Đã nhận",
        confirmed: "Đã xác nhận, đang xử lý",
        fixed_here: "Đã sửa trên máy bạn",
        update_needed: "Đã sửa ở {component} {version}",
        need_info: "Cần thêm thông tin",
        not_a_bug: "Không phải lỗi",
      },
    },
    openButton: "Gửi phản hồi",
    modalTitle: "Gửi phản hồi Beta Test",
    modalDesc:
      "Báo lỗi, hiệu năng hoặc góp ý trực tiếp. Không tự động chụp màn hình hay gửi dữ liệu cá nhân.",
    categoryLabel: "Bạn muốn gửi gì?",
    categories: {
      bug: "Lỗi",
      crash: "Văng game",
      performance: "Hiệu năng",
      gameplay: "Lối chơi",
      suggestion: "Đề xuất",
      other: "Câu hỏi / Khác",
    },
    categoryHints: {
      bug: "Có thứ hoạt động sai",
      crash: "Tự tắt hoặc treo cứng",
      performance: "Giật, lag, tải lâu",
      gameplay: "Nhiệm vụ, thưởng, độ khó",
      suggestion: "Muốn thêm hoặc đổi gì đó",
      other: "Thắc mắc, không phải lỗi",
    },
    categoryFirst: "Chọn một loại ở trên để viết tiếp.",
    imagesWaiting: "Đã nhận {count} ảnh. Chọn một loại ở trên để viết tiếp.",
    questionPlaceholder: "Bạn muốn hỏi điều gì?",
    suggestionPlaceholder: "Bạn muốn thêm hoặc đổi gì, và vì sao?",
    titleLabel: "Tiêu đề",
    titlePlaceholder: "Tóm tắt ngắn gọn (tối đa 150 ký tự)",
    descriptionLabel: "Mô tả chi tiết",
    descriptionPlaceholder: "Mô tả những gì đã xảy ra...",
    stepsLabel: "Các bước tái hiện lỗi (tùy chọn)",
    stepsPlaceholder: "1. Mở launcher...\n2. Bấm vào...",
    expectedLabel: "Kết quả mong đợi (tùy chọn)",
    expectedPlaceholder: "Điều gì đáng lẽ phải xảy ra...",
    attachmentsLabel: "Ảnh đính kèm (tối đa 3 ảnh · 5 MiB/ảnh)",
    dropzoneHint: "Kéo thả ảnh, chọn tệp hoặc nhấn Ctrl+V để dán từ clipboard",
    dropzoneSub: "Chỉ nhận ảnh PNG, JPEG hoặc WebP.",
    pickImages: "Chọn ảnh",
    removeImage: "Xóa ảnh",
    diagnosticsTitle: "Dữ liệu chẩn đoán tùy chọn (mặc định tắt)",
    includeLauncherLog: "Đính kèm nhật ký Launcher (đã ẩn mật khẩu)",
    includeBackendLog: "Đính kèm nhật ký máy chủ game (đã ẩn mật khẩu)",
    includeSystemInfo: "Đính kèm thông tin phần cứng & OS (không gồm tên máy/user)",
    privacyNote: "Launcher không gửi tài khoản, mật khẩu, save hay đường dẫn cá nhân.",
    versionsTitle: "Thông tin phiên bản tự động đính kèm",
    previewToggleShow: "Xem trước dữ liệu chẩn đoán",
    previewToggleHide: "Ẩn dữ liệu chẩn đoán",
    previewLoading: "Đang tạo bản xem trước...",
    previewEmpty: "Chưa có mục chẩn đoán tùy chọn nào được chọn.",
    uploadingLabel: "Đang tải lên...",
    submitButton: "Gửi phản hồi",
    retryDispatchButton: "Thử gửi lại",
    cancelButton: "Hủy",
    closeButton: "Đóng",
    sendAnotherButton: "Gửi phản hồi khác",
    savedDispatchedTitle: "Đã gửi phản hồi",
    savedDispatchedDesc: "Cảm ơn bạn. Bạn có thể xem trạng thái trong mục Lỗi đã gửi.",
    savedPendingTitle: "Đã lưu phản hồi, chưa chuyển đến tác giả",
    savedPendingDesc: "Nội dung đã an toàn trên máy chủ. Bấm Thử gửi lại, phản hồi sẽ không bị trùng.",
    feedbackIdLabel: "Mã phản hồi",
    errorRequired: "Vui lòng nhập tiêu đề và mô tả.",
    errorTooManyImages: "Chỉ được đính kèm tối đa 3 ảnh.",
    errorImageTooLarge: "Mỗi ảnh phải nhỏ hơn hoặc bằng 5 MiB.",
    errorInvalidImage:
      "Tệp không phải ảnh PNG, JPEG hoặc WebP hợp lệ (đã kiểm tra chữ ký nhị phân).",
    errorTotalTooLarge: "Phản hồi quá lớn. Hãy bớt ảnh.",
    errorCancelled: "Đã hủy quá trình gửi phản hồi.",
    labelLauncher: "Launcher",
    labelGame: "Game",
    labelBackend: "Backend",
    labelChannel: "Kênh",
    labelLanguage: "Ngôn ngữ",
  },
};

const en: Dictionary = {
  textMenu: { cut: "Cut", copy: "Copy", paste: "Paste", selectAll: "Select all" },
  drop: {
    image: "Drop the image here to attach it to your feedback",
    zip: "Drop to open the Mods page",
    unsupported: "The launcher only takes PNG, JPEG or WebP images",
    busy: "Close the open window first, then drop it again",
    onlyImages: "Only the images were added to your feedback. Other files were left out.",
    modHere: "A ZIP file is a mod. On the Mods page, use the add button and choose that file.",
  },
  common: {
    loading: "Opening the Launcher...",
    loadFailed: "The Launcher could not read its data.",
    retry: "Try again",
    close: "Close",
    dismiss: "Dismiss",
    minimizeWindow: "Minimize window",
    closeWindow: "Close window",
    gameActions: "Game actions",
    links: "Community and source links",
    on: "On",
    off: "Off",
    selected: "In use",
    select: "Select",
  },
  closing: {
    title: "The game is running",
    desc: "Closing the Launcher stops the server on this PC, so the game has to exit too. Your progress is saved first.",
    stay: "Stay",
    confirm: "Exit game and close",
    working: "Saving and closing...",
  },
  nav: {
    home: "Home",
    accounts: "Accounts",
    settings: "Settings",
  },
  home: {
    profileCount: "{count} profiles",
    tipProfiles: "Click the profile name at the top right or below the Play button to switch profiles or turn off auto sign-in.",
    steps: {
      verify_environment: "Checking the game and save",
      start_backend: "Starting the server on this PC",
      wait_backend_ready: "Waiting for the server",
      spawn_game_client: "Opening the game",
      monitor_and_shutdown: "Playing",
    },
    updatesTab: "Updates",
    tipsTab: "Tips",
    packageReady: "Game package ready",
    packageAttention: "Attention required",
    selectProfile: "Select profile",
    noProfileTitle: "No profiles yet",
    noProfileHint: "Create a profile or import a save to start playing.",
    noProfileCaption: "No profile yet · Create one to play",
    localProfileSub: "Local profile · Last played",
    neverPlayed: "Never played",
    createNewProfile: "+ New profile",
    autoSignInLabel: "Automatically sign in to game",
    launchingAsPrefix: "Launching as",
    autoLoginEnabled: "Auto-login enabled",
    manualSignIn: "Manual sign-in (in-game)",
    menuVerify: "Quick check of game files",
    menuGameSettings: "Game Settings",
    menuOpenGame: "Open game folder",
    menuBackupSave: "Backup active save",
    menuStopGame: "Safe stop session",
    manageProfiles: "Manage profiles",
    drawerSubtitle:
      "Choose a local profile to launch OverField. Auto-login can be toggled anytime.",
    socialWebsite: "Official Website (aiorila.com)",
    socialFacebook: "Facebook Group",
    socialGithubBackend: "GitHub Backend (OverField-LH)",
    socialGithubLauncher: "GitHub Launcher (Aiorila-LHLauncher)",
    socialDiscord: "Discord Community",
    cta: {
      not_installed: "Install",
      downloading: "Downloading...",
      installing: "Installing...",
      update_available: "Update",
      ready: "PLAY",
      starting_backend: "Starting...",
      playing: "Playing",
      corrupted: "Repair",
    },
  },
  errors: {
    unknown: "Something went wrong. Try again. If it keeps happening, send feedback and attach the launcher log.",
    cancelled: "Cancelled.",
    diskSpace: "Not enough disk space: {need} GB needed, {free} GB free.",
    diskFull: "The disk is full. Free up some space and try again.",
    portBusy: "The Launcher could not open any port, including {1}. Check your security software or restart your PC.",
    portInvalid: "Invalid port. Use different numbers from 1024 to 65535.",
    nameTaken: "A profile with this name already exists.",
    nameLength: "The name must be 2 to 32 characters long.",
    nameChars: "The name cannot contain \\ / : * ? \" < > |",
    nameReserved: "This name is reserved. Choose another one.",
    profileProtected: "This profile is protected, so it cannot be changed or deleted.",
    profileMissing: "This profile was not found. Restart the launcher.",
    backupMissing: "This backup is missing or damaged.",
    serverNotPublished: "The game server is not available to download yet. Try again later.",
    serverMissing: "The game server is not installed. Open Game settings and check for Backend updates.",
    backendFileMissing: "The Backend file you chose is gone. Open Game settings, then choose a file again or go back to the installed version.",
    backendFileInvalid: "This file is not an OverField Backend (lh-server.exe).",
    saveMissing: "The save file of this profile was not found.",
    saveEmptied: "The save of this profile is empty. The launcher left it as it is and did not put a new character in its place. Restore a backup.",
    saveExists: "A save with this name already exists. Choose another profile name.",
    saveInvalid: "This file could not be read. Choose an OverField save file.",
    serverRunning: "The game server is already running.",
    serverStopped: "The game server is not running.",
    closeGame: "Close the game, then try again.",
    busy: "The launcher is busy. Wait for it to finish, then try again.",
    versionSaves: "This version cannot open your saves, so it was not installed. Your saves are safe.",
    versionWithdrawn: "This version was withdrawn. Choose another one.",
    versionUnavailable: "This version cannot be downloaded right now. Choose another one or try later.",
    versionDamaged: "The copy on this PC is missing or damaged. Choose another version.",
    staleChannel: "The server sent outdated update information, so nothing was installed. Try again later.",
    launcherTooOld: "A newer launcher is needed. Update the launcher first.",
    modConflict: "This mod changes the same files as {1}. Turn that one off first.",
    modTooLarge: "This mod is too large.",
    modMissing: "This mod is no longer installed.",
    modInvalid: "This file is not a valid mod or is damaged.",
    feedbackLimit: "Too many reports. Try again in {1} seconds.",
    feedbackDown: "The report could not be sent. Your text is still here; try again in a few minutes.",
    imageInvalid: "An image cannot be used. Attach up to 3 PNG, JPEG or WebP images under 5 MB each.",
    feedbackTooLarge: "The report is too large. Remove an image.",
    feedbackLogTooLarge: "The log is too large to send. Untick it and send again.",
    feedbackRequired: "Fill in the title and description, within the length limit.",
    feedbackCode: "That report code is not valid.",
    updateRollback: "The update was interrupted. The backup is kept. Restart your PC, then open the launcher again.",
    signature: "The download is not signed by the author, so it was rejected. Try again later.",
    downloadDamaged: "The download is incomplete or damaged. Try again.",
    folderNotEmpty: "This folder is not empty. Choose a new or empty folder.",
    folderForbidden: "This folder cannot be used. Choose another one.",
    gameFolder: "The game was not found in this folder. Choose the game's install folder.",
    oldFolderLeft: "The game was moved, but the old folder could not be removed. You can delete it yourself.",
    accessDenied: "Windows blocked access to a file. Check your antivirus or choose another folder.",
    fileInUse: "A file is in use by another program. Close that program and try again.",
    fileMissing: "A required file is missing. Use Check and repair game files.",
    gameDataMissing: "Some game data is missing. Press Update to download it.",
    gameStop: "The game has not finished closing, so the Launcher stays open. Exit the game, then close again.",
    gameStart: "The game could not start. Use Check and repair game files, then try again.",
    serverStart: "The game server could not start. Try again. If it still fails, restart your PC.",
    uninstallerMissing: "The uninstaller could not be opened.",
    launcherUpdate: "The launcher could not be updated. Check for launcher updates and try again.",
    notPublished: "This is not on the server yet. Try again later.",
    network: "Could not reach the server. Check your connection and try again.",
    badChannel: "The update information on the server is broken. Try again later.",
  },
  notices: {
    profileCreated: "Created profile {name}.",
    saveImported: "Imported the save into profile {name}.",
    renamed: "Renamed to {name}.",
    profileDeleted: "Profile deleted.",
    backupSaved: "Save backed up: {name}",
    gameUpdateFound: "Game {version} is available, {count} files to download.",
    gameLatest: "The game is up to date ({version}).",
    gameReady: "The game is ready ({version}).",
    gameMoved: "Moved the game to {path}",
    launcherLatest: "The launcher is up to date (v{version}).",
    launcherUnpublished: "No launcher update has been published yet.",
    backendLatest: "The backend is up to date ({version}).",
    backendUnpublished: "No backend update has been published yet.",
    rootReady: "Install folder created at {path}",
    stopping: "Stopping the game.",
    filesOk: "The game files are complete.",
    filesMissing: "This folder is missing game files. Use Check and repair game files.",
    backgroundSet: "Background changed.",
    portNumber: "Ports must be numbers.",
    portsSaved: "Saved ports HTTP {http}, TCP {tcp}.",
    logsCopied: "Log copied.",
    exported: "Exported to {path}",
    restored: "Restored {name}",
    gameDirSet: "Game folder changed.",
    speedSet: "Download limit: {value} MB/s",
    speedUnlimited: "Download speed is unlimited.",
    workersSet: "Parallel downloads: {value}",
    serverStarted: "Game server started.",
    serverStopped: "Game server stopped.",
    selected: "Selected {name}",
  },
  accounts: {
    title: "Account Profiles",
    subtitle: "Each profile is its own playthrough. Pick one, start fresh or copy existing progress.",
    createButton: "New profile",
    activeBadge: "Active",
    protectedBadge: "Protected",
    saveReady: "Save ready",
    saveEmpty: "Not played yet",
    saveMissing: "Save file missing",
    pickSave: "Choose a save file.",
    pickSource: "Choose a profile to copy.",
    setActive: "Set Active",
    backupSave: "Backup Save",
    rename: "Rename",
    delete: "Delete",
    lastPlayed: "Last played",
    neverPlayed: "Never played",
    protectedHint: "This profile is protected. You can only back it up or copy it.",
    createModalTitle: "New profile",
    createModalDesc: "Choose a name, a picture and how to start.",
    displayNameLabel: "Profile name",
    displayNamePlaceholder: "e.g. RotaExplorer",
    chooseAvatar: "Choose Avatar",
    saveInitMode: "How do you want to start?",
    newSave: "Start fresh",
    newSaveDesc: "A new character from the beginning of the game.",
    cloneSave: "Copy existing progress",
    cloneSaveDesc: "Continue from an existing profile. The old one stays as it is.",
    cloneSourceLabel: "Copy from profile",
    cancel: "Cancel",
    createConfirm: "Create profile",
    renameTitle: "Rename Profile",
    renameConfirm: "Save Name",
    deleteTitle: "Delete profile",
    deleteConfirmText: "This profile and all its progress will be deleted from this PC. Are you sure?",
    deleteButton: "Delete profile",
    importButton: "Import a save",
    importModalTitle: "Import a save",
    importModalDesc: "Choose a save file on this PC to make a new profile from it.",
    sourceFileLabel: "Save file",
    sourceFilePlaceholder: "Choose a save file (.sqlite3)",
    chooseFile: "Browse File",
    importSafeNote: "The original file stays as it is. The launcher only copies it.",
    importConfirm: "Import save",
  },
  repair: {
    modalTitle: "Choose the game folder",
    modalDesc: "Several copies of the game were found. Choose the one you want to play.",
    selectBtn: "Use This Client",
    autoFixedPrefix: "Game folder set:",
    notFound: "The game was not found on this PC.",
  },
  firstRun: {
    launcherFile: "Launcher",
    title: "Choose where to install",
    subtitle: "The launcher, game and saves will be kept in this folder.",
    rootLabel: "Install folder",
    browse: "Browse",
    previewTitle: "Folders that will be created",
    confirm: "Create and continue",
    hint: "Your existing saves are not affected.",
    noteTools: "Update tools",
    noteCache: "Downloads and backups",
    noteLogs: "Logs",
    noteBackend: "Game server",
    noteSaves: "Your saves",
    noteGame: "Game",
  },
  discovery: {
    downloadGame: "Download the game",
    title: "Locating OverField Game Folder",
    subtitle: "The launcher is looking for the game on this PC. If you know where it is, choose the folder below.",
    searching: "Looking for the game",
    downloading: "Downloading the search tool",
    verifying: "Checking the folders found",
    needsChoice: "Several copies of the game were found. Choose one.",
    notFound: "The game was not found. Choose its folder below.",
    stopped: "Search stopped.",
    found: "Game found",
    usingSystemEverything: "Using Everything already on this PC",
    usingPortableEverything: "Everything Portable",
    manualLabel: "Or paste / browse the game folder now",
    manualPlaceholder: "e.g. E:\\OverField\\Client",
    browse: "Browse",
    applyNow: "Apply Now",
    completeBadge: "Complete!",
    completeHint: "The game was found. This window will close.",
    cancel: "Cancel & Close",
    pickCandidate: "Use This Client",
    notFoundTitle: "Not Found Automatically",
    retry: "Scan Again",
    toolOffer: "To search further, the launcher needs to download the Everything search tool (about 2 MB) from voidtools.com and GitHub. It only runs the publisher's original files and closes them when the search ends. If you would rather not download it, choose the game folder below.",
    toolDownload: "Download and search further",
    toolFailed: "The tool could not be downloaded, or the file was not the original and was discarded.",
  },
  updates: {
    newTag: "New",
    latestTag: "Latest",
    pinnedTag: "Pinned",
    warningTag: "Warning",
    update: "Update",
    openVersions: "Change version",
    upToDate: "You are on the latest version",
    pinnedTo: "Staying on {version}",
    newerExists: "{version} is available",
    revokedInstalled: "The installed version was withdrawn. Switch to another one",
    noChangelog: "No change list for this version yet.",
    checkedAt: "Checked at {time}",
    offline: "Server unreachable. You can still play",
    signature: "An update with a bad signature was rejected",
    notChecked: "Updates not checked yet",
    recheck: "Check again",
    signatureToast:
      "The update on the server has an invalid signature and was rejected. The game still runs on the installed version.",
    dialogTitle: "New Backend version",
    dialogDesc: "{from} → {to}",
    changes: "What changed",
    download: "Download size: {size}",
    backupNote: "The launcher backs up every save before updating.",
    updateAndPlay: "Update and play",
    updateNow: "Update now",
    playCurrent: "Play current version",
    skip: "Skip this version",
    later: "Later",
    updating: "Updating",
    onceADay: "The launcher asks once a day. You can always update from the Updates card.",
    versionsTitle: "Backend versions",
    versionsDesc:
      "Go back to an older version when a new one has a bug. The launcher stays on your choice until you change it.",
    releasesOnGithub: "Releases on GitHub",
    versionsOffline: "Server unreachable. Only versions on this PC are listed.",
    installed: "In use",
    latest: "Latest",
    onDisk: "On this PC",
    revoked: "Withdrawn",
    retired: "No longer available",
    use: "Use this version",
    followLatest: "Use the latest version",
    blockedBySession: "Close the game and wait for downloads before changing versions.",
    switchTitle: "Switch to Backend {version}",
    switchDesc: "Every save is backed up first.",
    switchFromDisk: "Already on this PC. No download needed.",
    switchDownload: "{size} to download.",
    switchPinNote: "The launcher stays on this version and stops asking about updates.",
    planning: "Checking saves",
    saveCompatible: "Works as it is",
    saveDowngrade: "Converted to the older format, progress kept",
    saveRestore: "This version cannot open it. The backup from {time} will be restored",
    saveBlocked: "This version cannot open it, and no backup fits",
    acceptBlocked:
      "I understand: saves with a warning go back to an older backup or cannot be played on this version. The current saves are still backed up.",
    confirmSwitch: "Switch version",
    cancel: "Cancel",
    switching: "Switching version",
    switched: "Now using Backend {version}",
    pickFile: "Choose another file on this PC",
    ownFile: "Your own file",
    backToInstalled: "Use the installed version",
    backToInstalledDone: "Back to the installed Backend",
    fileTitle: "Use this Backend file?",
    fileDesc:
      "All saves are backed up first. The launcher uses this file and stops asking about updates until you change it back.",
    fileWarning:
      "The launcher cannot check where this file came from, so only use one you trust. If it is older than a save, that save may not open until you return to the newer version.",
    useFile: "Use this file",
    game: {
      title: "Game version",
      desc: "Go back to an older game when a new one has problems. The launcher stays on your choice until you change it.",
      onlyOne: "Only one game version is available right now.",
      planning: "Working out the download size",
      switchTitle: "Switch to Game {version}",
      switchDesc: "Your saves and any files you added, such as mods, stay as they are. Original game files that were changed are replaced.",
      download: "Downloads about {size} ({files} files).",
      switched: "Now using Game {version}",
    },
  },
  mods: {
    title: "Mods",
    desc: "Mods are used only while the game runs. The original files come back when you quit.",
    empty: "No mods yet.",
    install: "Install a mod from a ZIP",
    installed: "Mod installed",
    toggle: "Turn {name} on or off",
    remove: "Remove {name}",
    removeDesc: "The mod is deleted from the launcher. Your saves are not affected.",
    confirmRemove: "Remove mod",
    removed: "Mod removed",
    cancel: "Cancel",
    outdated: "Made for another game version, so it cannot be used. Look for a newer version of the mod.",
    conflict: "Changes the same files as {mods}. Turn that off first.",
    nextStart: "The game is running. Changes apply the next time you start it.",
    trust: "Only install mods from people you trust.",
  },
  updater: {
    checkGameUpdate: "Check Game Update",
    verifyRepairSha256: "Check and repair game files",
    moveInstallFolder: "Move Install Folder",
    checkLauncherUpdate: "Check Launcher Update",
    checkUpdateBackend: "Check Backend Update",
    speedLimitLabel: "Download Speed Limit (MB/s)",
    speedLimitHint: "A speed limit of 0 means unlimited.",
    apply: "Apply",
    workersLabel: "Parallel Download Workers",
    pause: "Pause",
    resume: "Resume",
    cancel: "Cancel",
    filesUnit: "files",
    etaLeft: "{time} left",
    eta: { hours: "h", minutes: "min", seconds: "s" },
    launcherUpdateReady: "Launcher update available",
    updateLauncherNow: "Update Launcher",
    channelsTitle: "Downloads and updates",
    gameChannelLabel: "Game Channel URL",
    launcherChannelLabel: "Launcher Channel URL",
    backendChannelLabel: "Backend Channel URL (lh-server.exe)",
    devShaBypassTitle: "Bypass SHA-256 (Dev Only)",
    devShaBypassDesc:
      "Compiled only with --features dev-bypass. Never available in Release builds.",
    phase: {
      idle: "Idle",
      checking: "Checking",
      downloading: "Downloading",
      verifying: "Verifying",
      applying: "Applying",
      paused: "Paused",
      ready: "Ready",
      error: "Error",
    },
  },
  settings: {
    noLogs: "No log entries.",
    noBackups: "No backups yet.",
    imageFiles: "Images",
    restoreFrom: "Backup of {name}",
    restoreInto: "will replace {name} (UID {uid})",
    restorePick: "Choose a profile to restore into",
    title: "Launcher Settings",
    subtitle: "Configure player experience or unlock developer diagnostics and backend controls.",
    launcherTab: "Launcher Settings",
    gameTab: "Game & Updates",
    modsTab: "Mods",
    advancedTab: "Advanced (Dev)",
    aboutTab: "About",
    aboutDesc: "A launcher for the OverField preservation project. Every update is checked before it is installed.",
    advancedToggle: "Advanced / Developer Mode",
    advancedToggleDesc:
      "Reveal lh-server console, port overrides, game import verification, and save backups.",
    gameDirLabel: "Game Installation Folder",
    browse: "Browse",
    playBehaviorLabel: "On Game Launch",
    playMinimizeWindow: "Minimize Launcher window",
    playKeepOpen: "Keep Launcher open",
    saverTitle: "Memory-saving mode",
    saverDesc: "Turns off animation and draws the launcher without the graphics card. While you play, the launcher window is released completely and waits as an icon next to the clock. It opens again when the game ends.",
    saverRestart: "Reopen the window to apply everything. The launcher and the game keep running.",
    saverReopen: "Reopen window",
    saverPlay: "Memory-saving mode is on: the window is released when the game starts.",
    languageLabel: "Interface Language",
    autoCheckUpdates: "Check for updates automatically",
    autoCheckUpdatesDesc: "Look for new Launcher and Backend versions on startup, and ask before playing.",
    backgroundLabel: "Home Key Art Backdrop",
    bgDefault: "Default Key Art",
    bgGradient: "Minimalist Gradient",
    bgCustom: "Custom Image",
    chooseImage: "Choose Image",
    advConsoleTitle: "Backend Console & Logs",
    advManualBackendTitle: "Manual lh-server Control",
    advPortsTitle: "Network Port Configuration",
    advImportTitle: "Import Existing Game Build",
    advFoldersTitle: "Quick Open Directories",
    advBinariesTitle: "Available lh-server Binaries",
    advBackupsTitle: "Backup & Restore Save Data",
    advSimulatorTitle: "8-State Play Button Simulator",
    dryRunLabel: "Dry-Run Mode (Mock Orchestrator)",
    dryRunDesc:
      "Simulate the 5-step launch lifecycle and all CTA states without touching external binaries.",
    startBackend: "Start Backend",
    stopBackend: "Stop Backend",
    backendRunning: "Running",
    backendStopped: "Stopped",
    httpPort: "HTTP Port",
    tcpPort: "TCP Gateway Port",
    applyPorts: "Apply Ports",
    portsHint: "Preferred ports. If another program is using one, the Launcher moves to a free port for that session.",
    portsRunning: "Running on HTTP {http}, TCP {tcp}.",
    importDirBtn: "Select & Verify Folder",
    openGameDir: "Game Folder",
    openBackendDir: "Backend Folder",
    openSavesDir: "Saves Folder",
    openLogsDir: "Logs Folder",
    uninstallTitle: "Uninstall",
    uninstallDesc: "Remove the launcher, or only clear the cache, backend, game or logs. You see everything that will be deleted before you confirm.",
    uninstallOpen: "Open uninstaller",
    createManualBackup: "Create backup",
    restoreBackup: "Restore",
    restoreConfirmTitle: "Confirm Save Restore",
    restoreConfirmDesc:
      "The current save of the profile you choose will be replaced with this backup.",
    restoreTargetLabel: "Target Profile",
    copyLogs: "Copy",
    exportLogs: "Export .log",
    clearLogs: "Clear",
  },
  feedback: {
    mine: {
      newTab: "New report",
      listTab: "My reports",
      knownTab: "Known issues",
      knownIntro:
        "Issues the author has looked at and written up. Their status is compared with the versions on your PC.",
      knownEmpty: "No issues have been published yet.",
      reportedByYou: "You reported this too",
      intro: "Only you can see this list. States are compared with the versions on this PC.",
      empty: "No reports are saved on this PC yet.",
      loading: "Loading states",
      offline: "Server unreachable. Showing states from the last check.",
      signature: "The issue list on the server has a bad signature and was rejected. Showing older states.",
      yourReport: "You wrote",
      codeOnly: "Report added by code",
      sentOn: "Sent on {date}",
      stillHappening: "Still happens",
      addInfo: "Add information",
      followUp: "Following up on {id}",
      followUpLine: "[Follow-up to report {id}]",
      followUpHint: "Add something new: when it happens, what you did, what changed...",
      followUpRequired: "Add some information before sending.",
      update: "Update",
      addCodeLabel: "Have an older feedback code?",
      addCodePlaceholder: "fb-...",
      addCode: "Add",
      addCodeError: "That feedback code is not valid.",
      states: {
        received: "Received",
        confirmed: "Confirmed, in progress",
        fixed_here: "Fixed on this PC",
        update_needed: "Fixed in {component} {version}",
        need_info: "More information needed",
        not_a_bug: "Not a bug",
      },
    },
    openButton: "Feedback",
    modalTitle: "Send Beta Test Feedback",
    modalDesc:
      "Report bugs, crashes, performance issues, or suggestions. No screenshots or personal data are collected automatically.",
    categoryLabel: "What would you like to send?",
    categories: {
      bug: "Bug",
      crash: "Crash",
      performance: "Performance",
      gameplay: "Gameplay",
      suggestion: "Suggestion",
      other: "Question / Other",
    },
    categoryHints: {
      bug: "Something works wrong",
      crash: "Closes itself or freezes",
      performance: "Stutter, lag, slow loading",
      gameplay: "Quests, rewards, difficulty",
      suggestion: "Something to add or change",
      other: "A question, not a bug",
    },
    categoryFirst: "Choose a type above to continue.",
    imagesWaiting: "{count} image(s) added. Choose a type above to continue.",
    questionPlaceholder: "What would you like to ask?",
    suggestionPlaceholder: "What would you add or change, and why?",
    titleLabel: "Title",
    titlePlaceholder: "Brief summary (max 150 chars)",
    descriptionLabel: "Description",
    descriptionPlaceholder: "Describe what happened...",
    stepsLabel: "Steps to reproduce (optional)",
    stepsPlaceholder: "1. Open launcher...\n2. Click...",
    expectedLabel: "Expected result (optional)",
    expectedPlaceholder: "What should have happened...",
    attachmentsLabel: "Screenshots (max 3 images · 5 MiB each)",
    dropzoneHint: "Drag & drop images, browse files, or press Ctrl+V to paste",
    dropzoneSub: "PNG, JPEG or WebP images only.",
    pickImages: "Choose images",
    removeImage: "Remove image",
    diagnosticsTitle: "Optional diagnostics (off by default)",
    includeLauncherLog: "Attach the launcher log (passwords hidden)",
    includeBackendLog: "Attach the game server log (passwords hidden)",
    includeSystemInfo: "Attach OS & hardware specs (no username/hostname)",
    privacyNote: "The launcher never sends accounts, passwords, saves or personal paths.",
    versionsTitle: "Version info attached automatically",
    previewToggleShow: "Preview diagnostic data",
    previewToggleHide: "Hide diagnostic data",
    previewLoading: "Building preview...",
    previewEmpty: "No optional diagnostic items selected.",
    uploadingLabel: "Uploading...",
    submitButton: "Submit Feedback",
    retryDispatchButton: "Try sending again",
    cancelButton: "Cancel",
    closeButton: "Close",
    sendAnotherButton: "Send another report",
    savedDispatchedTitle: "Feedback sent",
    savedDispatchedDesc: "Thank you. You can follow its state under My reports.",
    savedPendingTitle: "Feedback saved, not yet passed to the author",
    savedPendingDesc: "Your report is safe on the server. Try sending again; it will not be duplicated.",
    feedbackIdLabel: "Feedback ID",
    errorRequired: "Please provide both a title and a description.",
    errorTooManyImages: "Maximum 3 screenshots allowed.",
    errorImageTooLarge: "Each image must be 5 MiB or smaller.",
    errorInvalidImage:
      "File is not a valid PNG, JPEG, or WebP image (signature verification failed).",
    errorTotalTooLarge: "The report is too large. Remove an image.",
    errorCancelled: "Feedback upload cancelled.",
    labelLauncher: "Launcher",
    labelGame: "Game",
    labelBackend: "Backend",
    labelChannel: "Channel",
    labelLanguage: "Language",
  },
};

export function getDictionary(lang: UiLanguage): Dictionary {
  return lang === "en" ? en : vi;
}

/** Fills `{name}` placeholders in a dictionary text. */
export function fill(text: string, values: Record<string, string>): string {
  return text.replace(/\{(\w+)\}/g, (whole, key: string) => values[key] ?? whole);
}
