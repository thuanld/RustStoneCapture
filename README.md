<div align="center">

# RustStone Capture

### Chụp màn hình nhẹ tênh, chỉnh ảnh cháy máy. À nhầm, máy không cháy 🔥

**1 file exe. Khoảng 2 MB. Không cài đặt. Miễn phí.**

[![Tải về](https://img.shields.io/github/v/release/thuanld/RustStoneCapture?label=T%E1%BA%A3i%20v%E1%BB%81&color=5B21B6)](https://github.com/thuanld/RustStoneCapture/releases/latest)
[![Miễn phí](https://img.shields.io/badge/license-Freeware-4D7C0F)](LICENSE-EXE.txt)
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
| Dung lượng file | khoảng **2 MB** |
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
| Vùng chữ nhật rồi ghim lên màn hình | `Ctrl + F9` |
| Cửa sổ cuộn (trang dài) | `Ctrl + Alt + PrtSc` |
| Vùng cỡ cố định, chụp lại vùng trước | tự đặt trong Cài đặt |

**Ghim để vừa nhìn vừa làm.** `Ctrl + F9`, kéo một vùng: ảnh nằm yên đúng chỗ đó, nổi trên mọi cửa sổ, không cướp bàn phím. Kéo để dời, lăn chuột để phóng to thu nhỏ, `Ctrl` + lăn để nhìn xuyên qua, `1` để về cỡ thật. Bấm đúp để mở trong editor, `Esc` hoặc chuột giữa để đóng, chuột phải để xem hết. Muốn ảnh nào chụp cũng ghim thì chọn trong **Sau khi chụp**; trong editor có **Ảnh > Ghim lên màn hình**. Ghim được 30 ảnh một lúc, lỡ đóng thì tìm trong **Gần đây**: ảnh ghim và ảnh đóng trong editor dùng chung danh sách này, giữ 30 ảnh mới nhất.

Có luôn hẹn giờ 3 / 5 / 10 giây, tự chụp theo chu kỳ, chụp kèm con trỏ chuột. Thanh chụp nổi trên màn hình nhưng **không lọt vào ảnh**, khỏi phải ẩn tay.

**Thanh chụp bằng kính, thích dựng đâu thì dựng.** Có sẵn từ đầu: thanh chụp trong như kính, thấy mờ mờ thứ phía sau. Kéo chỗ sáu chấm tới mép nào là nó hít vào mép đó: trên dưới thì nằm ngang, trái phải thì tự đứng dọc. Lười kéo thì chọn trong menu **Vị trí thanh chụp**. Không đụng tới, nó trượt vào mép, chừa lại đúng một vạch nhỏ; để chuột lên vạch là nó ló ra. Rê tới nút nào có bong bóng mách tên và phím tắt nút đó. Lớp kính cần Windows 11 22H2 trở lên và hiệu ứng trong suốt đang bật; máy khác vẫn đủ trò, chỉ là màu đặc. Không ưng thì tắt **Tự ẩn thanh chụp ở mép màn hình**, thanh chụp về kiểu cũ, đứng yên một chỗ.

Lười viết hướng dẫn? Chọn **Ghi hướng dẫn** trong menu của thanh chụp rồi cứ làm như bình thường: mỗi cú bấm thành một ảnh cửa sổ ngay trước lúc bấm, có vòng khoanh và sẵn câu "Hình 1: Bấm vào đây...". Bấm **Xong** là các bước mở ra trong editor, tối đa 30 bước, gộp hay bỏ bước trong **Điền chú thích**. Phím gõ không bị ghi, nhưng chữ đang hiện trên màn hình thì có trong ảnh nha.

## Quay màn hình, máy yếu cũng cân

Bấm `Ctrl + F11`, kéo một vùng (hoặc bấm vào cửa sổ, hoặc `Enter` để lấy cả màn hình), đếm 3-2-1 là quay. Bấm `Ctrl + F11` lần nữa là có file MP4 nằm sẵn trong thư mục ảnh.

<div align="center">
<img src="docs/images/record-bar.png" alt="Thanh quay: đang quay, bật micro và webcam, tạm dừng, đã lưu" width="640">
</div>

- `Ctrl + F12` để tạm dừng. Thanh quay có luôn nút dừng, bỏ, bật tắt tiếng máy. Thanh và khung **không lọt vào video**.
- **Micro luôn tắt** cho tới khi bạn tự bấm nút micro, và lúc bật thì nút đỏ rực, khỏi sợ lộ chuyện nhà.
- Đang quay thì cạnh đồng hồ có chấm đỏ: bấm là dừng và lưu, chuột phải để tạm dừng, bật tắt micro hoặc bỏ. Khi dùng Remote Desktop mà quay cả màn hình, thanh quay ẩn đi và chấm đỏ lo hết.
- `Ctrl + F10` khi đang quay: video **phóng to 2x** quanh chuột rồi đi theo chuột, bấm lần nữa là về cỡ thường. Màn hình của bạn không đổi gì.
- Quay vùng nhỏ thì có thể cho **vùng quay đi theo chuột** (bật trong **Cài đặt > Quay**). Chỉ cần tiếng thì vào menu **Chỉ thu tiếng**, được file M4A.
- Muốn có mặt mình trong video thì bật **webcam** trên thanh quay: tròn hoặc chữ nhật, bốn góc, ba cỡ, đổi được cả khi đang quay. Lần quay nào cũng bắt đầu với webcam tắt; bật mới mở, tắt là đóng ngay.
- **Hẹn giờ quay...** trong menu: sau mấy phút hoặc vào một giờ, và quay bao lâu thì tự dừng rồi lưu. Có đếm ngược 10 giây trước khi quay; máy ngủ mất lúc đó thì RustStone báo là đã lỡ chứ không quay muộn.
- Quay xong: **Mở**, **Mở thư mục**, **Chép** để dán thẳng vào chat, **Cắt**, hoặc **Xóa** (lỡ tay thì có **Hoàn tác**).
- **Cắt** để bỏ đầu đuôi thừa, chính xác từng hình, video 10 phút chỉ vài giây. Phần bị cắt không còn nằm trong file mới. Cần ảnh động thì bấm **Lưu GIF**: biết trước file nặng cỡ nào. Bản gốc luôn giữ nguyên. Video quay từ trước thì vào menu **Cắt video...**, nhưng chỉ nhận video do RustStone quay.
- Máy sập giữa chừng? Lần mở sau RustStone tự cứu phần đã quay rồi báo một câu. Ổ gần đầy thì tự dừng và lưu.

### ✂️ Cắt đầu đuôi, xuất GIF ngay tại chỗ

<div align="center"><img src="docs/images/record-cut.png" alt="Cửa sổ Cắt video" width="820"></div>

### ⏰ Hẹn giờ rồi đi pha trà

<div align="center"><img src="docs/images/record-timer.png" alt="Hộp hẹn giờ quay" width="400"></div>

30 hay 60 hình mỗi giây, đếm ngược, vòng tròn chỗ bấm chuột, phím tắt: chỉnh trong **Cài đặt > Quay**.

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
| `Q` | Nhãn "Hình 1, 2, 3", qua tab tự đếm tiếp | | |

Mẹo nhỏ:

- Kéo chú thích là nó tự căn thẳng hàng với mấy cái xung quanh. Giữ `Alt` để thả tự do.
- Chữ, ảnh, emoji, khung và elip xoay được: kéo nút tròn phía trên, giữ `Shift` để xoay từng 15°, bấm đúp để về 0°.
- Chuột phải vào hàng Vibe để lưu kiểu đang dùng thành mẫu riêng.
- Nhiều ảnh thì **Ảnh > Điền chú thích** cho gõ một lèo, kéo đổi thứ tự rồi đánh số lại. **Tệp > Lưu cả bộ** gom hết vào một thư mục mới.
- Bật **Ảnh > Gõ chú thích ngay khi chụp xong**: chụp là có sẵn "Hình 1: " chờ gõ, chụp tiếp thì nó tự giữ chữ rồi qua ảnh sau. `Enter` để giữ, `Esc` để bỏ.
- Chuột phải vào một số bước để đếm từ số khác, khỏi lo ảnh sau lại bắt đầu từ 1.
- `Ctrl+Shift+C` để lấy chữ trong ảnh (hoặc trong vùng đang chọn). Tiếng Việt có dấu thì nhớ soát lại.
- **Ảnh > Tìm thông tin nhạy cảm** tìm e-mail, số điện thoại, số thẻ, mã bí mật, địa chỉ IP, địa chỉ web, ngày tháng rồi che giúp. Địa chỉ web và ngày tháng thì tự tick khi cần, lần sau nó nhớ. Có thể còn sót, nhất là địa chỉ MAC và IPv6 vì thường không nhận ra được, nên xem lại trước khi gửi.
- Lỡ đóng ảnh? **Tệp > Gần đây**, hoặc **Gần đây** trong menu của thanh chụp và khay hệ thống, mở lại được, chú thích vẫn sửa được. Muốn giữ lâu thì **Lưu để sửa sau** ra file `.rstone`.

Lưu được PNG, JPG, BMP, GIF, TIF và WebP không mất chất lượng: ảnh chữ và giao diện thường chỉ bằng nửa file PNG, ảnh chụp thật thì giảm ít hơn (mỗi cạnh tối đa 16383 điểm; dài hơn hoặc máy thiếu bộ nhớ thì lưu PNG). In được luôn, có **In cả bộ** gom mọi tab thành một PDF.

</details>

## Tải về và quẩy

1. Vào [**Releases**](https://github.com/thuanld/RustStoneCapture/releases/latest), tải `RustStoneCapture.exe`
2. Bấm đúp để chạy, không cần cài
3. Bấm `Ctrl + PrtSc`, kéo một vùng, bắt đầu vẽ

**Windows hiện bảng xanh "Windows protected your PC"?** File chưa có chữ ký số (mua chứng chỉ tốn tiền lắm 🥲). Nếu bạn tin repo này thì bấm *More info* rồi *Run anyway*. Còn lăn tăn thì so mã SHA-256 ở trang Releases.

**Bấm PrtSc lại ra Snipping Tool?** Windows 11 đang giữ phím đó. Tắt nó trong Settings > Accessibility > Keyboard, hoặc đổi phím trong Cài đặt của app.

## Nói thật cho vuông

- Quay video mới có phần cơ bản: cắt được đầu đuôi và xuất GIF, nhưng chưa bỏ được khúc giữa. Webcam chưa có ô xem trước, chỉ thấy mình khi mở video.
- Chỉ chạy trên Windows. Mới thử trên **Windows 11**, chưa thử Windows 10.
- Đây là bản **0.4.1**, còn mới. Gặp bug thì [mở issue](https://github.com/thuanld/RustStoneCapture/issues), kèm ảnh chụp càng tốt (có app rồi đó 😏).
- App không có mã kết nối mạng: ảnh nằm trên máy bạn. Mặc định ảnh lưu ở `Pictures\RustStone`.
- Ảnh vừa đóng được giữ lại trên máy để sửa tiếp: 30 ảnh gần nhất, tối đa 14 ngày và 500 MB. Chúng **không mã hóa** và còn cả phần đã che hoặc cắt bỏ. Tắt hoặc xóa hết trong Cài đặt. Ảnh đang sửa mà chưa lưu ra file (chép thôi thì chưa tính) có bản nháp tạm, cũng không mã hóa, kể cả khi đã tắt phần giữ ảnh: máy sập hay Windows bị tắt ngang thì lần sau RustStone hỏi mở lại, còn đóng bình thường thì bản nháp bị xóa ngay. File `.rstone` cũng vậy, nên đừng gửi nó thay cho ảnh.

## Tự build (bản 0.1.0)

Từ bản 0.2.0, RustStone chỉ phát hành file exe, xài miễn phí. Mã nguồn trong repo này là của **bản 0.1.0**: có chụp và chỉnh ảnh, chưa có quay màn hình và các món mới ở trên.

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

- **File exe từ bản 0.2.1:** [miễn phí](LICENSE-EXE.txt) cho cá nhân, công ty và cả việc kiếm tiền. Chia sẻ file gốc thoải mái, nhưng không được bán hay sửa rồi phát hành lại.
- **Mã nguồn trong repo này (bản 0.1.0) và file exe 0.1.0, 0.2.0:** giấy phép [MIT](LICENSE).

Thành phần bên thứ ba ở [THIRD-PARTY.txt](THIRD-PARTY.txt).

RustStone lấy cảm hứng tính năng từ FastStone Capture nhưng là dự án độc lập, viết mới từ đầu, không liên quan tới FastStone Soft.

<div align="center">

**Thấy xài được thì thả ⭐ cho tác giả có động lực fix bug nha!**

</div>
