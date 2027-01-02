<div align="center">

<img src="docs/readme-assets/mascot-wave.gif" width="112" alt="Mascot đang vẫy tay chào">

# Aiorila-LHLauncher

### Trình khởi chạy dành cho người chơi OverField-LH

**Tiếng Việt** &nbsp;·&nbsp; [English](README.en.md)

[![Tải launcher](https://img.shields.io/badge/GitHub-T%E1%BA%A3i%20launcher-238636?style=for-the-badge)](https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases/latest)

[![Phiên bản mới nhất](https://img.shields.io/github/v/release/Anhdatdz11/Aiorila-LHLauncher?style=flat-square&label=Phi%C3%AAn%20b%E1%BA%A3n&color=238636)](https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases/latest)
![Windows 10/11 x64](https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-2776A8?style=flat-square)
![Beta Test](https://img.shields.io/badge/Tr%E1%BA%A1ng%20th%C3%A1i-Beta%20Test-F2C200?style=flat-square)

[Giới thiệu](#giới-thiệu) &nbsp;·&nbsp;
[Cài đặt](#cài-đặt) &nbsp;·&nbsp;
[Tính năng](#tính-năng) &nbsp;·&nbsp;
[Phản hồi Beta](#phản-hồi-beta) &nbsp;·&nbsp;
[OverField-LH](https://github.com/Anhdatdz11/OverField-LH)

<img src="docs/readme-assets/launcher-home.webp" width="100%" alt="Trang chủ Aiorila-LHLauncher với tiến trình tải game">

<sub>Giao diện bản 1.0.0 Beta Test.</sub>

</div>

## Giới thiệu

Aiorila-LHLauncher là launcher đồng hành của **OverField-LH**. Launcher tải game, chạy máy chủ ngay trên máy bạn và quản lý save, nên bạn không cần dùng dòng lệnh hay tự build runtime Rust.

| | |
| :--- | :--- |
| **🎮 Tải và khởi chạy**<br>Quản lý quá trình tải game và mở game từ giao diện launcher. | **👤 Hồ sơ người chơi**<br>Quản lý danh tính đăng nhập cục bộ và các save khác nhau. |
| **🛡️ Kiểm tra và sao lưu**<br>Giao diện kiểm tra dữ liệu game, sao lưu save và quản lý backend. | **⚙️ Cá nhân hóa**<br>Ngôn ngữ, ảnh nền, hành vi khi khởi chạy và cấu hình tải xuống. |

Đây là bản Beta Test. Nếu gặp lỗi, hãy gửi [phản hồi](#phản-hồi-beta) ngay trong launcher.

## Cài đặt

Tải bản mới nhất tại **[GitHub Releases](https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases/latest)**, mục **Assets**:

| Tệp | Dành cho |
| :--- | :--- |
| `AiorilaLH-Setup-…-win64.exe` | **Nên dùng.** Bộ cài khoảng 5 MB, tự tải launcher và tạo lối tắt. |
| `Aiorila-LHLauncher-…-win64.zip` | Bản portable: giải nén toàn bộ rồi mở `AiorilaLH.exe`. |
| `SHA256SUMS.txt` | Mã SHA-256 để kiểm tra các tệp trên. |

Nếu bản mới nhất chưa kèm bộ cài, hãy dùng bản portable.

### Yêu cầu hệ thống

- Windows 10 (1809 trở lên) hoặc Windows 11, bản 64-bit.
- [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/), có sẵn trên Windows 11 và hầu hết máy Windows 10.
- Game tải về khoảng 25 GB; máy chủ cục bộ khoảng 35 MB.

### Các bước cài đặt

1. Tải `AiorilaLH-Setup-…-win64.exe` từ [GitHub Releases](https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases/latest).
2. Mở bộ cài, chọn thư mục cài đặt và tùy chọn tạo lối tắt Desktop.
3. Chọn **Tải & Cài Đặt Launcher**. Bộ cài chỉ cài launcher, không kèm sẵn game.
4. Mở launcher, tạo hồ sơ người chơi mới hoặc nhập save (`.sqlite3`) có sẵn.
5. Tải game trong launcher, hoặc chọn thư mục game bạn đã có.
6. Bấm **VÀO GAME**. Lần đầu, launcher tự tải máy chủ cục bộ rồi mở game.

Từ bản 0.9.0, bạn không cần cài lại: vào **Cài đặt → Cài đặt game & Cập nhật** và bấm **Kiểm tra cập nhật Launcher**.

<p align="center">
  <img src="docs/readme-assets/launcher-installer.webp" width="680" alt="Bộ cài Aiorila-LHLauncher">
</p>

<details>
<summary><strong>Cảnh báo bảo mật khi tải hoặc mở bộ cài</strong></summary>

Launcher chưa có chữ ký số Authenticode, nên trình duyệt và Windows SmartScreen có thể cảnh báo như trong hai GIF bên dưới. Cảnh báo không tự chứng minh rằng tệp an toàn hay độc hại. Máy Windows 11 đang bật Smart App Control sẽ chặn hẳn launcher.

Chỉ tải từ [GitHub Releases](https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases) của repository này. Trước khi mở, hãy so mã SHA-256 của tệp với `SHA256SUMS.txt`:

```powershell
Get-FileHash .\Aiorila-LHLauncher-1.2.3-BetaTest-win64.zip -Algorithm SHA256
```

Nếu mã không khớp, hãy xóa tệp và tải lại. Không tắt phần mềm bảo mật để chạy một tệp bạn chưa xác minh được.

<table>
<tr>
<td width="50%" valign="top">
<strong>Cảnh báo của trình duyệt</strong><br>
<img src="docs/readme-assets/browser-download-warning.gif" width="100%" alt="Ví dụ hộp cảnh báo tải xuống">
</td>
<td width="50%" valign="top">
<strong>Microsoft Defender SmartScreen</strong><br>
<img src="docs/readme-assets/smartscreen-tutorial.gif" width="100%" alt="Ví dụ hộp thoại SmartScreen của Windows">
</td>
</tr>
</table>

Tham khảo: [Hướng dẫn cài ứng dụng từ Internet của Microsoft](https://support.microsoft.com/en-us/windows/apps/how-to-install-programs-from-online-sources-on-windows) · [SmartScreen](https://support.microsoft.com/en-us/edge/how-can-smartscreen-help-protect-me-in-microsoft-edge).

</details>

## Tính năng

### Hồ sơ và save người chơi

Quản lý nhiều hồ sơ cục bộ, chọn hồ sơ đang hoạt động, tạo danh tính mới, nhập save SQLite hoặc sao lưu tiến trình. Hồ sơ canonical được bảo vệ: chỉ có thể sao lưu hoặc nhân bản.

[![Giao diện Account Profiles](docs/readme-assets/launcher-profiles.webp)](docs/readme-assets/launcher-profiles.webp)

### Chọn hồ sơ và khởi chạy game

Mở bảng chọn hồ sơ để chọn tài khoản cục bộ cho phiên chơi tiếp theo. Tại đây cũng có tùy chọn đăng nhập tự động, tạo danh tính mới, nhập save và mở trình quản lý hồ sơ.

[![Bảng chọn hồ sơ](docs/readme-assets/launcher-select-profile.webp)](docs/readme-assets/launcher-select-profile.webp)

Nút menu bên cạnh **VÀO GAME** mở nhanh các tùy chọn game: cài đặt, kiểm tra và sửa tệp (bao gồm SHA-256), kiểm tra cập nhật, di chuyển hoặc mở thư mục cài đặt và sao lưu save đang hoạt động.

<p align="center">
  <img src="docs/readme-assets/game-options-tutorial.gif" width="420" alt="Nút tùy chọn game bên cạnh PLAY">
</p>

### Cập nhật và tùy chỉnh

<table>
<tr>
<td width="50%" valign="top">
<strong>Game &amp; Updates</strong><br>
<a href="docs/readme-assets/launcher-game-updates.webp"><img src="docs/readme-assets/launcher-game-updates.webp" width="100%" alt="Giao diện cài đặt Game & Updates"></a><br>
Chọn hoặc di chuyển thư mục, đặt tốc độ tải và số luồng, kiểm tra bản cập nhật, xác minh/sửa dữ liệu game (SHA-256) và quản lý cập nhật backend.
</td>
<td width="50%" valign="top">
<strong>Launcher Settings</strong><br>
<a href="docs/readme-assets/launcher-settings.webp"><img src="docs/readme-assets/launcher-settings.webp" width="100%" alt="Giao diện Launcher Settings"></a><br>
Chọn ngôn ngữ, hành vi khi mở game, ảnh nền mặc định, gradient hoặc ảnh riêng; tùy chọn tự kiểm tra cập nhật backend.
</td>
</tr>
</table>

<sub>Bấm vào ảnh để xem kích thước đầy đủ. Kênh cập nhật được ký Ed25519 và tệp tải về được kiểm tra SHA-256; đây không phải tuyên bố kiểm định bảo mật độc lập.</sub>

### Mới trong 1.2.3

- **Cổng bận thì tự đổi:** khi có chương trình khác đang dùng cổng của launcher, nó tự chuyển sang cổng trống cho lần chơi đó. Số cổng trong Cài đặt giờ là cổng ưu tiên, và bạn không phải tự dò cổng nào còn trống.
- **Save rỗng không bị đè:** nếu file save của hồ sơ đã chơi bị rỗng (0 byte), launcher giữ nguyên và nhắc bạn khôi phục bản sao lưu. Trước đây nó tạo nhân vật mới đè lên.
- **Khôi phục an toàn hơn:** phần dữ liệu còn sót cạnh save hỏng được cất vào thư mục sao lưu trước khi bản khôi phục thay vào. Trước đây phần này bị xóa.

### Mới trong 1.2.2

- **Tự tải dữ liệu game còn thiếu:** khi thư mục game thiếu phần dữ liệu (catalog), nút chính chuyển thành **Cập nhật** và tải đúng phần đó. Trước đây launcher vẫn để nút **Vào game**, rồi báo nhầm là máy chủ có lỗi.
- **Báo lỗi đúng chỗ:** thiếu file trên máy không còn hiện thành lỗi của máy chủ cập nhật.
- **Không cần mở lại launcher** sau khi tải xong dữ liệu game: hồ sơ dùng được ngay.

### Mới trong 1.2.1

- **Giữ an toàn file gốc của game:** khi hai mod cùng sửa một file đều đang bật, launcher chỉ dùng một mod và ghi lý do vào nhật ký. Trước đây file gốc có thể bị thay bằng file của mod.
- **Sẵn sàng cho 1.3.0:** dùng chung danh sách mod với bản sau mà không làm hỏng game khi bạn đổi qua lại giữa hai bản.

### Mới trong 1.2.0

- **Dùng Backend W6.0.0:** launcher chỉ còn tải Backend từ `W6.0.0` trở lên. Bản cũ đã có trên máy vẫn dùng được, và save giữ nguyên khi cập nhật.

### Mới trong 1.1.1

- **Hỏi trước khi tải Everything:** launcher tự quét ổ đĩa trước. Chỉ khi bạn đồng ý, nó mới tải công cụ tìm kiếm Everything, và chỉ chạy tệp đúng mã SHA-256 của hãng.
- **Kéo thả ảnh** vào bất kỳ đâu trong cửa sổ launcher để gửi kèm phản hồi.
- **Chế độ tiết kiệm RAM** trong Cài đặt: tắt hiệu ứng động, và giải phóng cửa sổ launcher trong lúc bạn chơi.
- **Chọn tệp Backend trên máy:** dùng một tệp `lh-server.exe` khác và quay về bản đã cài bất cứ lúc nào. Save được sao lưu trước khi đổi.
- **Nhẹ hơn khi để không:** launcher gần như ngừng dùng CPU khi thu nhỏ, và hiệu ứng nền tốn ít CPU hơn trước.
- **Mở launcher lần thứ hai** sẽ hiện lại cửa sổ đang chạy.
- **Biểu mẫu phản hồi mới:** bạn tự chọn loại phản hồi, có thêm mục cho câu hỏi, và gửi được nhiều phản hồi liên tiếp.

### Mới trong 1.1.0

- **Cập nhật có hỏi trước:** launcher báo khi có Backend mới, tối đa một lần mỗi ngày, và sao lưu save trước khi cập nhật. Bạn có thể bỏ qua.
- **Quay về bản cũ:** chọn lại bản Backend hoặc Game trước đó trong Cài đặt.
- **Quản lý mod:** cài, bật, tắt và gỡ mod dạng ZIP.
- **Theo dõi phản hồi:** xem lại lỗi bạn đã gửi và danh sách lỗi đã biết.

### Gỡ cài đặt có chọn lọc

Mở từ **Cài đặt → Cài đặt trình khởi chạy → Gỡ cài đặt**, hoặc từ Installed apps của Windows nếu bạn dùng bộ cài. Trước khi xác nhận, bạn xem được đường dẫn, số tệp và dung lượng sẽ bị xóa.

- **Bốn lựa chọn:** gỡ toàn bộ, chỉ launcher, launcher + UserData, hoặc tự chọn từng thành phần.
- **Chỉ dọn cache hoặc log:** launcher vẫn mở, trừ khi đang tải hoặc tệp đang được sử dụng.
- **Được giữ lại:** game có sẵn của bạn, mod, tệp lạ và dữ liệu không chứng minh được là do launcher tạo.

Gỡ toàn bộ sẽ xóa cả save và ảnh chụp trong game. Hãy sao lưu trước nếu bạn còn muốn giữ.

[![Giao diện Uninstaller](docs/readme-assets/launcher-uninstaller.webp)](docs/readme-assets/launcher-uninstaller.webp)

## Phản hồi Beta

Biểu mẫu **Send Beta Test Feedback** cho phép nhập loại phản hồi, tiêu đề, mô tả, các bước tái hiện, kết quả mong đợi và đính kèm ảnh chụp màn hình tùy chọn.

Mở chức năng phản hồi bằng nút bong bóng hội thoại trên thanh công cụ phía trên Launcher.

[![Mở phản hồi Beta từ thanh công cụ](docs/readme-assets/feedback-tutorial.gif)](docs/readme-assets/feedback-tutorial.gif)

[![Giao diện gửi phản hồi Beta](docs/readme-assets/launcher-feedback.webp)](docs/readme-assets/launcher-feedback.webp)

Dùng biểu mẫu này để báo lỗi, crash, vấn đề hiệu năng hoặc góp ý. Log và thông tin hệ thống chỉ được gửi khi bạn tự bật, và bạn xem trước được dữ liệu. Đừng đính kèm token, thông tin đăng nhập hoặc dữ liệu cá nhân.

## Liên kết cộng đồng

Thanh công cụ phía bên phải Launcher cung cấp các lối tắt đến tài nguyên dự án và cộng đồng, bao gồm repository [OverField-LH](https://github.com/Anhdatdz11/OverField-LH) và [Aiorila-LHLauncher](https://github.com/Anhdatdz11/Aiorila-LHLauncher).

<p align="center">
  <a href="https://github.com/Anhdatdz11/Aiorila-LHLauncher"><img src="docs/readme-assets/launcher-community-links.webp" width="300" alt="Thanh liên kết cộng đồng với lối tắt đến GitHub Launcher"></a>
</p>

## Dành cho nhà phát triển

Launcher dùng Tauri 2, Rust, React 18 và Vite, chỉ build cho Windows. Bạn cần [Rust](https://rustup.rs/) (MSVC), Node.js 20 trở lên, Visual Studio Build Tools với workload C++ và `tauri-cli` 2.

```powershell
npm ci

# Chạy test (cần build giao diện trước)
npm run build
npm run build:installer
npm run build:uninstaller
cargo test --workspace --locked

# Chạy launcher ở chế độ phát triển
Set-Location src-tauri
cargo tauri dev
```

Để tạo ZIP portable và bộ cài trong `dist-release`:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-beta-release.ps1 -IncludeWebInstaller
```

<details>
<summary><strong>Cấu trúc mã nguồn</strong></summary>

| Thư mục | Nội dung |
| :--- | :--- |
| `src/`, `src-tauri/` | Launcher: giao diện React và phần lõi Rust |
| `src-installer/`, `installer/` | Bộ cài web |
| `src-uninstaller/`, `uninstaller/` | Trình gỡ cài đặt |
| `updater/` | `Updater.exe`, thay file launcher và khôi phục nếu lỗi |
| `crates/lh-tuf-core/` | Xác minh Ed25519/SHA-256 và danh sách file do launcher sở hữu |
| `tools/lh-signer/` | Công cụ ký kênh cập nhật; khóa riêng không nằm trong repository |
| `scripts/`, `r2-templates/` | Script đóng gói và mẫu kênh cập nhật |

</details>

Launcher chỉ nhận bản cập nhật được ký bằng khóa của dự án. Nếu bạn tự phát hành một bản fork, hãy dùng khóa và máy chủ của riêng bạn.

Một số hình ảnh và thành phần có giấy phép riêng, xem [NOTICE.md](NOTICE.md). Quy trình đối chiếu nguồn gốc và tái tạo bản build backend được ghi tại [docs/RELEASE_REPRODUCIBILITY.md](docs/RELEASE_REPRODUCIBILITY.md).

## Hệ sinh thái OverField-LH

| Dự án | Vai trò | Trạng thái |
| :--- | :--- | :--- |
| [**OverField-LH**](https://github.com/Anhdatdz11/OverField-LH) | Runtime máy chủ Rust độc lập; tài liệu kỹ thuật dành cho nhà phát triển | Beta |
| **Aiorila-LHLauncher** | Trình khởi chạy đồng hành dành cho người chơi | [1.2.3 Beta Test](https://github.com/Anhdatdz11/Aiorila-LHLauncher/releases/latest) |

> [!NOTE]
> Đây là dự án bảo tồn độc lập, không liên kết với hoặc được bảo trợ bởi nhà phát triển hay nhà phát hành OverField. Tên, artwork và thương hiệu của game thuộc về chủ sở hữu tương ứng.

<div align="center">

<img src="docs/readme-assets/mascot-wave.gif" width="72" alt="Mascot vẫy tay tạm biệt">

<sub>Aiorila-LHLauncher · Dự án đồng hành của OverField-LH · <a href="docs/readme-assets/ARTWORK.md">Nguồn hình ảnh</a></sub>

</div>
