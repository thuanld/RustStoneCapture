<div align="center">

# RustStone Capture

### Chụp màn hình nhẹ tênh, chỉnh ảnh cháy máy. À nhầm, máy không cháy 🔥

**1 file exe. Chưa tới 1 MB. Không cài đặt. Miễn phí.**

[![Tải về](https://img.shields.io/github/v/release/thuanld/RustStoneCapture?label=T%E1%BA%A3i%20v%E1%BB%81&color=5B21B6)](https://github.com/thuanld/RustStoneCapture/releases/latest)
[![MIT](https://img.shields.io/badge/license-MIT-4D7C0F)](LICENSE)
![Windows 11](https://img.shields.io/badge/Windows-11-0284C7)
![Rust](https://img.shields.io/badge/made%20with-Rust-E11D48)

<img src="docs/images/editor-dark.png" alt="Editor của RustStone Capture ở chế độ tối" width="900">

</div>

## Ủa, thêm một app chụp màn hình nữa hả?

Ừ, nhưng con này sinh ra vì mấy nỗi đau có thật:

- Máy yếu mà app chụp màn hình còn ngốn RAM hơn cả thứ đang cần chụp 💀
- Chụp xong phải mở app khác để vẽ mỗi cái mũi tên
- Gửi ảnh cho sếp rồi mới nhớ quên che số điện thoại khách

RustStone gom hết vào một file exe. Bấm phím, chụp, vẽ, che, dán. Xong, đi chơi.

## Trước và sau

| Trước | Sau |
|:---:|:---:|
| <img src="docs/images/before.png" alt="Ảnh gốc"> | <img src="docs/images/after.png" alt="Ảnh đã chú thích"> |
| Nhìn đâu cũng thấy số | Biết ngay phải nhìn đâu, thông tin khách đã che |

<sub>Tiệm trà sữa trong ảnh là hàng tự chế, số điện thoại cũng fake nha.</sub>

## Nhẹ cỡ nào?

| Chỉ số | Đo được |
|---|---|
| Dung lượng file | khoảng **0,8 MB** |
| RAM lúc chạy nền | khoảng **1,8 MB** |
| CPU lúc ngồi chờ | **0** |
| Chụp nguyên màn hình 1080p | khoảng **26 ms** |

<sub>Đo trên một máy Windows 11, màn hình 1080p. RAM là phần riêng của tiến trình (private). Máy bạn có thể khác chút.</sub>

Bí kíp: phần chạy nền chỉ giữ đúng việc chờ phím tắt. Editor là tiến trình riêng, đóng lại là trả RAM, không lưu luyến.

## Chụp kiểu gì cũng chiều

<div align="center">
<img src="docs/images/dock-light.png" alt="Thanh chụp, chế độ sáng">
<br><br>
<img src="docs/images/dock-dark.png" alt="Thanh chụp, chế độ tối">
</div>

| Kiểu chụp | Phím mặc định |
|---|---|
| Toàn màn hình | `PrtSc` |
| Cửa sổ đang mở | `Alt + PrtSc` |
| Cửa sổ / đối tượng dưới chuột | `Shift + PrtSc` |
| Vùng chữ nhật | `Ctrl + PrtSc` |
| Vùng vẽ tay | `Ctrl + Shift + PrtSc` |
| Cửa sổ cuộn (trang dài) | `Ctrl + Alt + PrtSc` |
| Vùng cỡ cố định, chụp lại vùng trước | tự đặt trong Cài đặt |

Có luôn hẹn giờ 3 / 5 / 10 giây, tự chụp theo chu kỳ, chụp kèm con trỏ chuột. Thanh chụp nổi trên màn hình nhưng **không lọt vào ảnh**, khỏi phải ẩn tay.

## Editor: chỗ đáng tiền nhất, mà lại free

<div align="center">
<img src="docs/images/editor-light.png" alt="Editor chế độ sáng, mở nhiều tab" width="900">
</div>

**Nhiều tab** như trình duyệt, chế độ **sáng / tối**, tiếng **Việt / Anh**. Chú thích vẽ rồi vẫn kéo, đổi màu, sửa chữ được, chưa ưng thì `Ctrl + Z`.

### 🔦 Đèn rọi: ép người ta nhìn đúng chỗ

<div align="center"><img src="docs/images/spotlight.png" alt="Công cụ đèn rọi" width="900"></div>

### 📜 Xé mép giấy cho có vibe

<div align="center"><img src="docs/images/torn-edge.png" alt="Hiệu ứng xé mép giấy" width="900"></div>

### 😎 Emoji và cả một menu biến hình

| 60 emoji màu | Menu Chỉnh ảnh |
|:---:|:---:|
| <img src="docs/images/emoji.png" alt="Bảng emoji"> | <img src="docs/images/adjust-menu.png" alt="Menu chỉnh ảnh"> |

<details>
<summary><b>Full đồ nghề và phím tắt (bấm để mở)</b></summary>

| Phím | Công cụ | Phím | Công cụ |
|:---:|---|:---:|---|
| `V` | Chọn, dời chú thích | `J` | Ngoặc |
| `D` | Chọn một vùng ảnh | `R` | Chữ nhật |
| `C` | Cắt ảnh | `O` | Elip |
| `T` | Chữ | `U` | Đa giác |
| `X` | Chữ có nền | `H` | Tô sáng |
| `K` | Bong bóng thoại | `M` | Bút dạ |
| `N` | Số bước 1, 2, 3 | `F` | Đổ màu |
| `A` | Mũi tên | `B` | Làm mờ, che thông tin |
| `L` | Đường thẳng | `S` | Đèn rọi |
| `W` | Mũi tên xịn | `G` | Kính lúp |
| `Y` | Đường gấp khúc | `E` | Tẩy |
| `P` | Vẽ tay | `I` | Emoji |

Lưu được PNG, JPG, BMP, GIF, TIF. In được luôn.

</details>

## Tải về và quẩy

1. Vào [**Releases**](https://github.com/thuanld/RustStoneCapture/releases/latest), tải `RustStoneCapture.exe`
2. Bấm đúp để chạy, không cần cài
3. Bấm `Ctrl + PrtSc`, kéo một vùng, bắt đầu vẽ

**Windows hiện bảng xanh "Windows protected your PC"?** File chưa có chữ ký số (mua chứng chỉ tốn tiền lắm 🥲). Nếu bạn tin repo này thì bấm *More info* rồi *Run anyway*. Còn lăn tăn thì so mã SHA-256 ở trang Releases, hoặc tự build từ mã nguồn, chỉ một lệnh.

**Bấm PrtSc lại ra Snipping Tool?** Windows 11 đang giữ phím đó. Tắt nó trong Settings > Accessibility > Keyboard, hoặc đổi phím trong Cài đặt của app.

## Nói thật cho vuông

- **Chưa quay video.** Đang trong kế hoạch.
- Chỉ chạy trên Windows. Mới thử trên **Windows 11**, chưa thử Windows 10.
- Đây là bản **0.1.0**, còn mới. Gặp bug thì [mở issue](https://github.com/thuanld/RustStoneCapture/issues), kèm ảnh chụp càng tốt (có app rồi đó 😏).
- App không có mã kết nối mạng: ảnh nằm trên máy bạn. Mặc định ảnh lưu ở `Pictures\RustStone`.

## Tự build

Cần [Rust](https://rustup.rs) bản MSVC trên Windows:

```sh
git clone https://github.com/thuanld/RustStoneCapture
cd RustStoneCapture
cargo build --release
```

File ra ở `target/release/ruststone.exe`.

<details>
<summary>Chạy test</summary>

```sh
cargo test --release
# Test trên màn hình thật, cần màn hình đang mở khóa:
cargo test --release --test desktop -- --ignored --test-threads=1
```

</details>

## Giấy phép

[MIT](LICENSE): xài, sửa, chia sẻ thoải mái, chỉ cần giữ lại ghi chú bản quyền. Thành phần bên thứ ba ở [THIRD-PARTY.txt](THIRD-PARTY.txt).

RustStone lấy cảm hứng tính năng từ FastStone Capture nhưng là dự án độc lập, viết mới từ đầu, không liên quan tới FastStone Soft.

<div align="center">

**Thấy xài được thì thả ⭐ cho tác giả có động lực fix bug nha!**

</div>
