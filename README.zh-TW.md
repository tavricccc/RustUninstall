<p align="center">
  <img src="docs/icon.png" alt="" width="96">
</p>

<h1 align="center">RustUninstall</h1>

<p align="center"><b>乾乾淨淨移除 Windows 程式，連同殘留一起清掉。</b></p>

<p align="center">
  <a href="../../releases/latest">下載</a> ·
  <a href="#可以做什麼">功能</a> ·
  <a href="#常見問題">常見問題</a>
  <br>
  <a href="README.md">English</a> · <strong>繁體中文</strong>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshot-dark.zh-TW.png">
    <img src="docs/screenshot.zh-TW.png" alt="RustUninstall 列出已安裝的 Windows 程式，支援即時搜尋、大小與安裝日期排序" width="820">
  </picture>
</p>

Windows 的解除安裝程式很少自己收尾。資料夾還留在 `Program Files` 和 `AppData`、桌面還留著失效捷徑、登錄檔也越積越多。RustUninstall 會先跑官方解除安裝程式，等它真的結束，再把留下的東西列給你看，讓你安心清乾淨。

## 開始使用

1. [下載安裝檔](../../releases/latest)並執行。需要 64 位元的 Windows 10 或 11。
2. RustUninstall 還沒有數位簽章，SmartScreen 可能會跳出警告。點**其他資訊**，再點**仍要執行**。
3. 打開 RustUninstall，找到要刪的程式，按右鍵或 **Delete** 就能解除安裝。

## 可以做什麼

### 找得到、看得清

- **即時搜尋。** 打字就能用名稱或發行者篩選，也能依名稱、發行者、大小或安裝日期排序。
- **不被雜訊干擾。** 系統元件和 Windows 更新預設隱藏；想看全部時再切到**全部項目**就好。
- **直接跳到來源。** 右鍵選單可以直接在檔案總管開啟安裝資料夾，或在登錄編輯程式跳到對應機碼。

### 把殘留清乾淨

<p align="center">
  <img src="docs/leftovers.zh-TW.png" alt="殘留項目檢視畫面，將剩下的資料夾、失效捷徑與登錄檔依信心度分組呈現" width="820">
</p>

- **真正等完才掃描。** 會追蹤官方解除安裝程式衍生出的子行程，確認程式真的移除後才開始掃殘留。
- **依信心度分組。** 殘留的安裝資料夾、失效捷徑和解除安裝機碼預設勾選；範圍較廣的 `AppData` 與 `Software` 登錄檔則預設不勾，讓你看過路徑再決定。
- **強制移除。** 官方解除安裝程式壞掉或找不到時，直接跳過並掃描殘留與登錄檔。
- **可以反悔。** 檔案預設移到資源回收筒，刪除任何登錄檔項目之前都會自動匯出一份 `.reg` 備份。
- **不動系統、不誤傷同廠軟體。** 受保護的系統路徑與共用執行環境刪不掉；同一個發行者底下若還裝有其他程式，也不會列出整個廠牌共用資料夾或機碼。

### 照你的習慣

淺色或深色、繁體中文或英文都可以。RustUninstall 會記得你上次的樣子。

## 資料留在你的電腦

RustUninstall 不用帳號、沒有廣告、不常駐背景、不做追蹤，也完全不連網。所有資料都不會離開你的電腦。

## 常見問題

**為什麼要系統管理員權限？**
移除 `Program Files` 裡的檔案和清理 `HKEY_LOCAL_MACHINE` 登錄檔都需要系統管理員權限。不給也能開，右下角會有一個小小的警告符號，之後想切換再點它就好。

**登錄檔備份存在哪裡？**
每次刪除登錄檔項目之前，RustUninstall 都會在 `%LOCALAPPDATA%\RustUninstall\backups\` 自動存一份標準 `.reg` 檔。需要還原時直接雙擊匯入即可。

**殘留刪了，硬碟怎麼還是滿的？**
檔案預設移到資源回收筒裡，清空之後空間才會回來。想跳過回收筒的話，可以在殘留畫面左下角勾選**永久刪除**。

## 自己編譯

需要先安裝 [Rust](https://rustup.rs)。

```sh
cargo run --release -p rustuninstall-app
```

要製作安裝檔，請先安裝 [NSIS](https://nsis.sourceforge.io)，再用 PowerShell 7 執行 `packaging/build-installer.ps1`。

## 授權

[Apache 2.0](LICENSE)
