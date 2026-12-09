<p align="center">
  <img src="assets/icon/icon-256.png" alt="Larp Launcher" width="128" height="128">
</p>

<p align="center">
  <a href="README.md">English</a> | <strong>Türkçe</strong>
</p>

<h1 align="center">Larp Launcher</h1>

<p align="center">
  <strong>LarpCity</strong> ve <strong>LarpCity Neo</strong> için canlı kaynak derleyici, sürüm arşivi ve oyun başlatıcı.
</p>

<p align="center">
  <a href="https://github.com/kadiratesdev/larp-launcher/releases/latest"><img src="https://img.shields.io/github/v/release/kadiratesdev/larp-launcher?style=flat-square" alt="Release"></a>
  <img src="https://img.shields.io/badge/Rust-edition%202024-orange?style=flat-square&logo=rust" alt="Rust">
  <img src="https://img.shields.io/badge/platform-Windows-0078D4?style=flat-square&logo=windows&logoColor=white" alt="Windows">
</p>

Larp Launcher iki projeyi derler ve başlatır. **LarpCity**, [larpcity/larp](https://github.com/larpcity/larp). **LarpCity Neo**, [larpcity/larpcity-neo](https://github.com/larpcity/larpcity-neo). Launcher açılınca birini seçersiniz. Her birinin klasörü, kaynak kopyası ve ayarları ayrıdır; biri diğerinin kurulumuna yazmaz. `.cmd` veya `.ps1` dosyasına gerek kalmaz.

Bu proje resmi bir larp aracı değildir; topluluk tarafından yazılmış bağımsız bir başlatıcıdır.

## Proje seçimi

| | LarpCity | LarpCity Neo |
| --- | --- | --- |
| Ne | Bildiğiniz sürüm | Yeni C++ sürümü |
| Kaynak | [larpcity/larp](https://github.com/larpcity/larp) | [larpcity/larpcity-neo](https://github.com/larpcity/larpcity-neo) |
| Klasör | Mevcut Larp klasörünüz | `%LOCALAPPDATA%\LarpNeo` |
| Modlar, Türkçe yama, sürüm paketleri | Var | Yok. Bunlar LarpCity'de kalır |

Üst çubuktaki **Proje değiştir** bu ekrana döner. Oyun, derleme veya kurulum sürerken kapalıdır. Ekranı atlamak için `LARP_EDITION` değerini `larp` veya `neo` yapın.

**Save Editör** kendi çalışma alanında açılır. GTA VI `7952987A` profilini klasörden veya ZIP dosyasından, tek bir kayıt yuvasını ise `.viss` arşivinden açabilirsiniz. Profil dışa aktarımı `saves` ve `storage` klasörlerini birlikte taşır. Yapılandırılmış LarpCity ve Neo profillerinde **Oyuna kaydet**, oyun kapalıyken seçili yuvayı günceller ve önceki sürümün `.viss` yedeğini alır. Diğer kaynaklardan açılan çalışma kopyalarını dışa aktarabilirsiniz. Açık profili yeniden okumak için **Diskten yenile** seçeneğini kullanın.

**Karakterler**, **Dünya** ve **Para ve envanter** sekmelerinde ilişki, iki suç profili, yetenek göstergeleri, can, para ve cephane gibi desteklenen alanları launcher içinde düzenleyebilirsiniz. Hikâyenin koyduğu sınırlar ilgili değerin yanında görünür. **Kayıt blokları**, araç, kıyafet, istatistik ve ilerleme verilerini JSON olarak açar. Her blok ayrı düzenlenebilir, içe ve dışa aktarılabilir. Birden fazla oyun sistemine bağlı değişiklikler ilgili verilerin birlikte düzenlenmesini gerektirir.

Launcher, yerleşik Rust kodlayıcısıyla kayıtları okur ve yazar. Hikâye düzenlemelerinde şifreleme verileri yerel 1.0.2.1 sürümünün `game_scarlett_master.exe` dosyasından okunur. Mevcut `.viss` arşivleri açılabilir. Kodlayıcının [OpenRage](https://github.com/ragetools/openrage) projesinden uyarlanan kısımları [MIT lisanslıdır](src/save_editor/LICENSE-OpenRage.txt).

## Ekran görüntüleri

<p align="center">
  <img src="docs/screenshots/tr/dashboard.png" alt="Ana ekran" width="900">
</p>

| Derleme | Parametreler | Loglar ve araçlar | Sürümler |
| --- | --- | --- | --- |
| <img src="docs/screenshots/tr/build.png" alt="Tek tuşla derleme araçları kartı"> | <img src="docs/screenshots/tr/settings.png" alt="Parametreler ekranı"> | <img src="docs/screenshots/tr/tools.png" alt="Loglar ve araçlar ekranı"> | <img src="docs/screenshots/tr/versions.png" alt="Sürüm listesi, notlar ve geri dönüş ekranı"> |

## Özellikler

- **İki proje, birbirinden ayrı.** Açılışta LarpCity veya LarpCity Neo sorulur. Geçiş klasörleri ve ayarları karıştırmaz.
- **Canlı kaynak derleme.** LarpCity'de release beklemeden [larpcity/larp](https://github.com/larpcity/larp) deposunun `main`, `amd-test` veya istediğiniz bir PR numarasından son commit'i çeker ve artımlı `cargo` derlemesiyle binary üretir. İsterseniz derlemeden önce `cargo test --workspace` çalıştırılabilir; üretilen replacement shader'lar `bin\shader-replace` klasörüne senkronize edilebilir.
- **LarpCity Neo.** [larpcity/larpcity-neo](https://github.com/larpcity/larpcity-neo) derlenir ve yalnız `%LOCALAPPDATA%\LarpNeo` içine kurulur. LarpCity klasörünüz olduğu gibi kalır. Neo'nun shader klasörü henüz yoksa launcher, LarpCity'dekini Neo'nun kendi klasörüne kopyalar.
- **Sabit exe adı, korunan pipeline önbelleği.** Yeni build her zaman seçtiğiniz sabit adla (ör. `larp-tr.exe`) kurulur. D3D12 / NVIDIA shader ve pipeline önbellekleri, `nv-profile` ayarı, MFG Unlocker ve Türkçe yama (`winmm.dll` / `victory.exe` host) bozulmadan kalır. Cargo `target` klasörü de korunur, sonraki güncellemeler daha hızlı derlenir.
- **Sürüm arşivi.** Her yeni derlemeden önce mevcut aktif binary SHA-256 ile doğrulanıp arşivlenir. Sol menüden eski bir sürüme tek tıkla dönebilir, etiket ekleyebilir, sabitleyebilir veya silebilirsiniz. Eski `larp-tr-prev*.exe` yedekleri de içeri aktarılabilir.
- **Profiller ve parametreler.** Konsol modu (Series S / Series X), FPS, MFG Unlocker, Streamline FG, D3D12 DRED, intro atlama, performans paneli, görüntü / upscaler / Reflex / HDR10, ses ve bellek, klavye-fare-DualSense ayarları ve özel `LARP_*` ortam değişkenleri arayüzden düzenlenir. Mevcut `launch-mfg.ps1` veya `.cmd` dosyasından içe aktarma ve birden fazla başlatma profili desteklenir. `game-dir.txt` ve `options.ini` de buradan senkronize edilebilir.
- **Yerleşik araçlar.** Pipeline preload (`LARP_PRELOAD=1`), NVIDIA shader heap (`nv-profile`) kontrolü ve yönetici yetkisiyle 1024 / 2048 MB uygulama, `zip-logs`, disk ve önbellek kullanımı, canlı oturum logu, diskteki log görüntüleyici ve `controls.ini` düzenleyici.
- **Tek tuşla derleme araçları.** Derleme sekmesi Git, MSVC C++ Build Tools, Windows SDK (DXC) ve Rust'ı denetler ve eksik olanları kurabilir. LarpCity Neo'da CMake ve Ninja da denetlenir. Kurulu araçlar da yeniden kurulup onarılabilir; kurulum akışını denemek için uygundur.
- **Otomatik çalışma zamanı bileşen kurucusu.** Oyunu başlatmadan önce çalışma klasöründe (`<Larp>\bin\`) seçili ayarlarınızın gerektirdiği **NVIDIA Streamline FG**, **MFG Unlocker** (`bin\mfg\winmm.dll`), **D3D12 Agility SDK ve VC++ Runtime**, **DLSS** ve **FSR** DLL'leri denetlenir. Eksik varsa açılan pencereden tek tıkla **Otomatik kur ve başlat** diyebilirsiniz: resmî GitHub sürümlerinden seçici HTTP Range indirmesi (276 MB yerine Streamline için yalnızca ~5–6 MB), CRC-32 / SHA-256 doğrulama ve atomik kurulum yapılır; Türkçe yamanın `bin\winmm.dll` dosyasına dokunulmaz. Tüm bileşenleri **Loglar ve araçlar → Araçlar ve disk** kartından da yönetebilirsiniz.
- **Türkçe yama kurucusu (zipi siz seçersiniz).** **Loglar ve araçlar → Türkçe yama**, **Derleme** ekranındaki hızlı çubuk ve **Parametreler → Görüntü ve MFG** üzerinden Sirius Çeviri Türkçe yamasını indirip zipi seçtiğinizde `winmm.dll` ve `siriusceviri.com.bin` dosyaları `bin\` içine otomatik kurulur ve `LARP_HOST_NAME=victory.exe` açılır. Bkz. [Türkçe yama](#türkçe-yama-sirius-çeviri).
- **9 arayüz dili.** English, Türkçe, 中文 (简体), Español, Русский, Français, Polski, Português ve Deutsch. İlk açılışta Windows ekran dilini izler, başlık çubuğundan veya Parametreler'den anında değiştirilir. Çevirisi eksik metinler İngilizce görünür.
- **Kendini güncelleme.** Açılışta son [GitHub release](https://github.com/kadiratesdev/larp-launcher/releases) denetlenir, `Larp-Launcher.exe` indirilir, SHA-256 (`Larp-Launcher.exe.sha256`) doğrulanır, exe yerinde değiştirilir ve uygulama yeniden başlar. Oyun, derleme veya kurulum sürerken güncelleme yapılmaz. Sürümler ekranından kapatılabilir.
- **Sürüm yönetimi.** **Sürümler** sekmesi yüklü sürümü, güncel olup olmadığınızı ve notlarıyla birlikte tüm GitHub release listesini gösterir. Her release için **Bu sürüme geç** düğmesi tek tıkla yükseltme veya geri dönüş sağlar (indirme SHA-256 ile doğrulanır; doğrulanabilir hash'i olmayan eski sürümlerde düğme kapalıdır). Geri dönüldüğünde otomatik güncelleme kapanır, böylece launcher hemen son sürüme atlamaz. Otomatik güncelleme anahtarı, **Güncellemeleri denetle** ve güncelleme günlüğü de burada.
- **GitHub API'ye nazik.** Sonuçlar ETag ile önbelleğe alınır (304 yanıtları limitten düşmez), son kontrol tazeyse açılış kontrolü atlanır, dallar yalnızca seçici açılınca çekilir, `GITHUB_TOKEN` / `GH_TOKEN`, `gh auth token` veya Parametreler'deki token limiti saatte 5000'e çıkarır ve limit dolunca tekrar tekrar denemek yerine beklenir.

## Gereksinimler

Launcher'ın kendisi Windows 10 veya 11 (x64) üzerinde çalışır.

LarpCity'yi kaynaktan derlemek için ayrıca şunlar gerekir:

- [Git](https://git-scm.com/)
- [Rust](https://rustup.rs/) (Cargo) — proje, reponun `rust-toolchain.toml` dosyasını kullanabilir veya siz sabit / özel bir toolchain seçebilirsiniz
- Windows SDK içindeki **DXC** shader derleyicisi
- **Visual Studio C++ Build Tools** (önerilir)

Bunlardan biri eksikse **Derleme** sekmesi sizin yerinize kurabilir. Ayrıntılar için [Tek tuşla derleme araçları](#tek-tuşla-derleme-araçları) bölümüne bakın.

LarpCity Neo için ayrıca Visual Studio 2022, CMake, Ninja ve Rust `1.98.1` gerekir. Derleme sekmesi CMake ve Ninja'yı kurabilir. Neo yine de Visual Studio C++ araçlarına ihtiyaç duyar.

Oyun dizini, proje klasörü ve sabit exe adı Parametreler ekranından ayarlanır. Her projenin kendisinindir.

## Tek tuşla derleme araçları

<p align="center">
  <img src="docs/screenshots/tr/build.png" alt="Derleme araçları kartı" width="900">
</p>

**Derleme** sekmesindeki **Derleme araçları** kartı Git, MSVC C++ Build Tools, Windows SDK shader derleyicisi (DXC) ve Rust'ı denetler. LarpCity Neo ayrıca CMake ve Ninja'yı da denetler. **Eksikleri tek tuşla kur** yalnızca eksik olanları kurar. **Kurulu olsa da yeniden kur / onar** kutusunu işaretleyin veya satırdaki **Yeniden kur / onar** düğmesini kullanın; araçlar zaten kuruluysa da aynı akış çalışır.

Kurulum önce `winget` ile yapılır, winget yoksa resmi kurulum dosyalarına geçilir. Rust kurulduktan sonra larp reposunun sabitlediği toolchain (şu anda `1.98.1`) de yüklenir. Visual Studio Build Tools adımı birkaç GB indirir, yönetici izni (UAC) ister ve birkaç dakika sürebilir. Hiçbir şey kaldırılmaz.

## Türkçe yama (Sirius Çeviri)

<p align="center">
  <img src="docs/screenshots/tr/patch.png" alt="Türkçe yama kartı" width="900">
</p>

Türkçe yama [Sirius Çeviri](https://siriusceviri.com/threads/grand-theft-auto-vi-turkce-yama-ps5-pc.20/) tarafından yapılmıştır ve bu repoda ya da launcher içinde **yoktur**. **Loglar ve araçlar → Türkçe yama** (veya **Derleme** ekranındaki hızlı çubuk / **Parametreler → Görüntü ve MFG**) bölümünü açın:

1. **Türkçe yamayı indir** düğmesiyle yama zipini indirin.
2. **Zip seç ve otomatik kur** (ya da bir klasör / iki ayrı dosya) ile seçin. Dosya penceresi İndirilenler klasöründe açılır; zip yerinde okunur ve iki dosyanın SHA-256'sı doğrulanır (bilinen paketle eşleşirse **Resmî paket doğrulandı** görünür; eşleşmeyen paket uyarıyla kabul edilir).
3. Launcher yalnızca `winmm.dll` ve `siriusceviri.com.bin` dosyalarını `<Larp>\mods\` içine otomatik kopyalar (geçici dosya + yeniden adlandırma; `bin\` içindeki mevcut kurulum olduğu yerde güncellenir) ve `LARP_HOST_NAME=victory.exe` ayarını açar; böylece oyunu başlattığınızda doğrudan Türkçe açılır. Aynı adda farklı bir dosya varsa (örneğin MFG Unlocker `winmm.dll`) önce `bin\patch-backup\<zaman>\` altına yedeklenir ve uyarı verilir. Aynı dosyalara dokunulmaz.
4. **Doğrula**, iki dosyanın da yerinde olduğunu ve yamanın yanındaki `tr_yama.log` dosyasının launcher'dan yapılan son başlatmadan yeni olduğunu denetler (yama yüklendiğinde bu dosyayı günceller).
5. **Kaldır**, yalnızca bilinen ya da launcher'ın kurduğu dosyaları siler ve varsa yedeği geri koyar.

Oyun ya da derleme çalışırken Kur ve Kaldır kapalıdır. `bin\mfg\winmm.dll` (MFG Unlocker) hiçbir zaman değiştirilmez.

> Yama yalnızca oyun `victory.exe` adıyla çalışırsa ve `host_name::apply` NVIDIA sorgusundan önce çalışırsa açılır. Bu düzeltme 7 Aralık 2026'dan itibaren `main`'dedir ([larpcity/larp#1751](https://github.com/larpcity/larp/pull/1751)). Derleme sekmesi kaynak uyumluluğuyla birlikte indirme ve tek tıkla zip kurma düğmelerini gösterir.

## Mods klasörü

Modlar sayfası LarpCity'ye aittir. LarpCity Neo mod, Türkçe yama ve trainer yüklemez.

larp'ın kendi mod yükleyicisi var: açılışta `<Larp>\mods\` içinde doğrudan duran her `.dll` ve `.asi` dosyasını yükler (ayrıca `<Larp>\bin\mods\` ve `%LOCALAPPDATA%\larp\mods\`), `LARP_NO_MODS=1` değilse. **Modlar** sayfası bu klasörü yönetir; launcher oyuna kendisi hiçbir şey enjekte etmez.

- **Kurulu modlar** `.dll`/`.asi` dosyalarını listeler. **Devre dışı bırak** dosyayı `mods\disabled\` içine taşır (alt klasörler yüklenmez), **Etkinleştir** geri taşır. Hiçbir dosya silinmez, aynı adlı farklı bir dosyanın üzerine yazılmaz.
- **Mod ekle** seçilen `.dll`/`.asi` dosyalarını ya da bir mod zipini `mods\` içine kopyalar (zipteki tek üst klasör atlanır, güvensiz yollar alınmaz). Türkçe yama zipi Türkçe yama kurulumuna yönlendirilir.
- **Türkçe yama**: yeni kurulumlar `mods\winmm.dll` + `mods\siriusceviri.com.bin` olur (yama `.bin` dosyasını kendi DLL'inin yanında arar ve `tr_yama.log`u oraya yazar). `bin\` içindeki mevcut kurulum olduğu yerde çalışmaya devam eder; **bin\ içindeki yamayı mods\ içine taşı** ayrı ve onaylı bir işlemdir: dosyaları önce kopyalayıp doğrular, sonra asılları `bin\patch-backup\<tarih>-mods\` içine taşır.
- **MFG Unlocker**: yeni kurulumlar `mods\mfg\winmm.dll` olur. D3D12 cihazından önce yüklenmesi gerekir ve kendisi de bir `winmm.dll` olduğu için `mods\` içinde durmaz; MFG Unlocker açıkken launcher onu larp'a `LARP_MFG_UNLOCKER_DLL` ile verir. Mevcut `bin\mfg\winmm.dll` yerinde güncellenir, larp onu kendisi bulmaya devam eder.
- **Kerosene**: Modlar sayfası, resmî [Kerosene](https://github.com/ACDevkit/Kerosene) larp paketini (`Kerosene-*-larp.zip`) SHA-256 doğrulamasından sonra kurar. `mods\ViceHook.dll`, `mods\Kerosene.asi`, `mods\Kerosene\` veri klasörü ve `bin\xinput1_4.dll` yükleyicisi yerleştirilir. Oyun içi menü F5 ile açılır. Kaldır, modülleri `mods\disabled\` içine taşır; `mods\Kerosene\` ayarları durur. Önceden var olan bir `bin\xinput1_4.dll` kenara alınır ve kaldırmada geri konur.

## Kurulum

1. [Releases](https://github.com/kadiratesdev/larp-launcher/releases/latest) sayfasından `Larp-Launcher.exe` veya `Larp-Launcher-v*-windows-x64.zip` dosyasını indirin.
2. Exe'yi istediğiniz bir klasöre koyup çalıştırın. Kurulum sihirbazı yoktur.

Kaynak kodundan derlemek için:

```powershell
git clone https://github.com/kadiratesdev/larp-launcher.git
cd larp-launcher
cargo build --release
.\target\release\larp-launcher.exe
```

## Kullanım

1. Launcher açılınca **LarpCity** veya **LarpCity Neo** seçin.
2. **Parametreler → Dizinler** bölümünde o projenin klasörünü, oyun dizinini ve sabit exe adını kontrol edin.
3. Ana ekrandan veya **Derleme** sekmesinden dalı (`main`, `amd-test`, …) seçin ya da bir PR numarası girin, ardından **Çek, derle ve kur** ile son sürümü üretin. PR numarası LarpCity içindir.
4. Profil, konsol modu ve FPS gibi hızlı ayarları ana ekrandan yapın; ayrıntılar Parametreler altındadır.
5. **Oyunu başlat** ile oynayın. LarpCity'de **Pipeline Preload** ile shader / pipeline önbelleğini önceden üretebilirsiniz.
6. Bir LarpCity derlemesine dönmek için sol menüdeki **Sürüm arşivi** listesinden **Aktif yap** deyin. Oyun veya derleme çalışırken sürüm değiştirilemez. Resmî larp sürüm paketleri **Oyun sürümleri** ekranından kurulur ve yalnız LarpCity klasörüne gider.

Ayarlar `%LOCALAPPDATA%\Larp-Launcher\config.json` dosyasında saklanır. LarpCity kaynak kopyasının varsayılan yeri `%LOCALAPPDATA%\Larp-Launcher\repo`. Neo'nunki `%LOCALAPPDATA%\Larp-Launcher\repo-neo`, çalışma klasörü ise `%LOCALAPPDATA%\LarpNeo`. LarpCity sürüm arşivi o projenin `bin\larp-archive\` klasöründe kalır.

## Proje yapısı

```
Larp-Launcher/
├── assets/icon/          # Uygulama ikonu, kenar çubuğu logosu
├── assets/fonts/         # Gömülü Inter yazı tipi (OFL)
├── docs/screenshots/     # README görselleri (en/ ve tr/)
├── src/
│   ├── main.rs           # Pencere ve başlatma
│   ├── app.rs            # Uygulama durumu
│   ├── theme.rs          # Tema, typography, ikon yükleme
│   ├── config.rs         # Ayarlar ve profiller
│   ├── edition.rs        # LarpCity ve LarpCity Neo, ayrı durur
│   ├── builder.rs        # Git + cargo, Neo için CMake
│   ├── archive.rs        # Sürüm arşivi ve SHA-256
│   ├── github.rs         # Repo durumu ve commit listesi
│   ├── runner.rs         # Oyun başlatma ve larp araçları
│   ├── installer.rs      # Tek tuşla derleme aracı kurulumu
│   ├── deps.rs           # Çalışma zamanı DLL denetleyicisi ve seçici HTTP Range kurucusu
│   ├── patch.rs          # Türkçe yama kurucusu (kullanıcının zipi)
│   ├── mods.rs           # mods\ klasörü: liste, aç/kapat, kurulum, yamayı taşıma
│   ├── kerosene.rs       # Modlar sayfasında Kerosene kurulumu (LarpCity)
│   └── ui/               # Seçim, ana ekran, derleme, parametreler, araçlar, kenar çubuğu
├── Cargo.toml
├── README.md
└── README.tr.md
```

## Teşekkür

- [larpcity/larp](https://github.com/larpcity/larp) — LarpCity, bu başlatıcının derlediği ve çalıştırdığı proje
- [larpcity/larpcity-neo](https://github.com/larpcity/larpcity-neo) — LarpCity Neo
- [Inter](https://github.com/rsms/inter) yazı tipi, [SIL Open Font License](assets/fonts/Inter-LICENSE.txt) altında

## Uyarı

Larp Launcher resmi bir ürün değildir; Rockstar Games, Take-Two Interactive veya larp projesinin yazarlarıyla bağlantılı değildir. GTA 6 ve ilgili işaretler ilgili sahiplerine aittir. Bu araç yalnızca kendi sahip olduğunuz dosyalar ve kendi makineniz üzerinde, kendi sorumluluğunuzda kullanılmak üzere sunulur.
