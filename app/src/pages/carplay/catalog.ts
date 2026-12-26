// The catalog of smartphone-projection retrofit projects (Apple CarPlay and
// Android Auto on older head units). Each entry is one open project, with the
// units it fits, where it is installed, its licence and the steps.
//
// This is only a guide and a launcher: Cloud-Diag reads the unit, shows the
// matching project, its licence and the steps, and opens the project's own
// release page. It carries none of the project files itself, so every project
// keeps its own licence and the person downloads it from its own page. To add
// a project Alp sends later, add an entry to PROJECTS below; nothing else has
// to change.

export type Brand = "audi" | "bmw";

// How the work reaches the unit. "sd" and "usb" happen in the unit itself from
// a prepared card or stick; "enet"/"obd" run from the PC. "tool" means a
// separate program does the install, which Cloud-Diag starts and whose output
// it shows.
export type Install = "sd" | "usb" | "enet" | "obd" | "tool";

// What the licence allows. "personal" projects forbid commercial use (sale,
// paid install); "open" are GPL/MIT and may be used commercially under their
// terms.
export type Licence = "open" | "personal";

// German is the source, English the fallback for every other language, Turkish
// is kept too because this is Alp's own tool.
export interface Localized {
  de: string;
  en: string;
  tr?: string;
}

// One action its tool offers. write: true changes the unit, so the interface
// asks for a confirmation and a backup first; read-only actions run freely.
export interface CarPlayToolAction {
  action: string;
  write: boolean;
  label: Localized;
}

// A command-line tool Cloud-Diag can run from inside the page, streaming its
// output here. It may be a different project than the card's own repo.
export interface CarPlayTool {
  // The tool's name, shown to the person.
  name: string;
  // github owner/repo of the tool, to open its page and download it.
  repo: string;
  actions: CarPlayToolAction[];
  // Show a field for the unit's address (ENET IP), passed as --host.
  host?: boolean;
}

export interface CarPlayProject {
  id: string;
  brand: Brand;
  // Short name shown in the list.
  name: string;
  // github owner/repo, for the link and the release page.
  repo: string;
  // The units it fits, in the person's words (shown as chips).
  units: string[];
  // true: gives Apple CarPlay. false: Android Auto only.
  carplay: boolean;
  androidAuto: boolean;
  // true: puts the phone's map on the digital cluster / Virtual Cockpit.
  cluster: boolean;
  install: Install[];
  licence: Licence;
  spdx: string;
  // true when the install needs an Apple MFi identity the project does not
  // supply (certificate.p7b + identity.pk8). The NBT projects do not: they use
  // the car's own Apple chip.
  needsMfi: boolean;
  // The release page to open (…/releases/latest unless a tag is pinned).
  release: string;
  steps: Localized[];
  note?: Localized;
  // When set, Cloud-Diag can launch this tool from the card and show its
  // output here, instead of only opening a page.
  tool?: CarPlayTool;
}

// github.com/<repo>
export const gh = (repo: string) => `https://github.com/${repo}`;

export const PROJECTS: CarPlayProject[] = [
  {
    id: "mib2q-carplay-rgi",
    brand: "audi",
    name: "CarPlay + Virtual Cockpit (MHI2Q)",
    repo: "luka-dev/mib2q-carplay-rgi",
    units: ["MIB2 High Qualcomm (MHI2Q)", "A4/A5 B9", "Q5", "Q7", "Virtual Cockpit"],
    carplay: true,
    androidAuto: false,
    cluster: true,
    install: ["sd"],
    licence: "open",
    spdx: "GPL-3.0-or-later",
    needsMfi: false,
    release: "https://github.com/luka-dev/mib2q-carplay-rgi/releases/latest",
    steps: [
      {
        de: "Zuerst die genaue MMI-Softwareversion unter Versionsinformation prüfen: erkannt werden US P5087/P5145, ER P5092/P5152, JP P1017 und die CN-Stände.",
        en: "First check the exact MMI software version under Version information: recognised are US P5087/P5145, ER P5092/P5152, JP P1017 and the CN builds.",
        tr: "Önce Versiyon bilgisinden tam MMI yazılım sürümünü kontrol et: tanınanlar US P5087/P5145, ER P5092/P5152, JP P1017 ve CN sürümleri.",
      },
      {
        de: "CarPlay muss freigeschaltet sein (FEC 00060800 und im 5F die CarPlay/USB-Codierung); sonst zuerst mit M.I.B. freischalten.",
        en: "CarPlay must be enabled first (FEC 00060800 and the CarPlay/USB coding in 5F); otherwise enable it with M.I.B. first.",
        tr: "CarPlay'in açık olması gerekir (FEC 00060800 ve 5F'te CarPlay/USB kodlaması); değilse önce M.I.B. ile aç.",
      },
      {
        de: "Eine M.I.B.-SD-Karte vorbereiten, den Ordner mod aus install_*.zip auf die Karte kopieren und in SD1 stecken.",
        en: "Prepare an M.I.B. SD card, copy the mod folder from install_*.zip onto it and put it in SD1.",
        tr: "Bir M.I.B. SD kartı hazırla, install_*.zip içindeki mod klasörünü karta kopyala ve SD1'e tak.",
      },
      {
        de: "Im Green Engineering Menu m.i.b. > Advanced Settings > Run Custom Script starten, iPhone dabei abgezogen lassen, danach die MMI neu starten.",
        en: "Run m.i.b. > Advanced Settings > Run Custom Script in the Green Engineering Menu with the iPhone disconnected, then restart the MMI.",
        tr: "Green Engineering Menu'de m.i.b. > Advanced Settings > Run Custom Script çalıştır, iPhone takılı olmasın, sonra MMI'yı yeniden başlat.",
      },
    ],
    note: {
      de: "Läuft nur mit MHI2Q und Virtual Cockpit. Analoge Kombiinstrumente werden nicht unterstützt. Die Installation sichert ersetzte Dateien, eine falsche Firmware kann die MMI aber am Audi-Logo hängen lassen.",
      en: "Runs only with MHI2Q and a Virtual Cockpit. Analogue clusters are not supported. The install backs up replaced files, but the wrong firmware can leave the MMI stuck on the Audi logo.",
      tr: "Yalnızca MHI2Q ve Virtual Cockpit ile çalışır. Analog gösterge paneli desteklenmez. Kurulum değiştirilen dosyaları yedekler, ama yanlış yazılım MMI'yı Audi logosunda takılı bırakabilir.",
    },
  },
  {
    id: "mib-cluster-map",
    brand: "audi",
    name: "Cluster-Karte (MIB2/2.5 High, Harman)",
    repo: "MacsInSpace/mib-cluster-map",
    units: ["MIB2 High Harman", "MIB2.5 High", "A3 8V", "A4 B9", "A6/A7 C7.5", "Q2", "TT 8S"],
    carplay: true,
    androidAuto: true,
    cluster: true,
    install: ["sd"],
    licence: "open",
    spdx: "GPL-3.0-only",
    needsMfi: false,
    release: "https://github.com/MacsInSpace/mib-cluster-map/releases/latest",
    steps: [
      {
        de: "Eine 2 bis 32 GB SD-Karte als FAT32 formatieren und den Inhalt der Release-ZIP (ClusterMap, Custom, metainfo2.txt, Swdlautorun.txt) in SD-Slot 1 kopieren.",
        en: "Format a 2 to 32 GB SD card as FAT32 and copy the contents of the release zip (ClusterMap, Custom, metainfo2.txt, Swdlautorun.txt) into SD slot 1.",
        tr: "2 ile 32 GB arası bir SD kartı FAT32 biçimlendir ve release zip'inin içindekileri (ClusterMap, Custom, metainfo2.txt, Swdlautorun.txt) SD yuva 1'e kopyala.",
      },
      {
        de: "Das Update startet meist von selbst; sonst MENU halten und Software-Update > SD-Karte. Bei Audi ist das Menü BACK + oben links und braucht den Entwicklermodus (5F).",
        en: "The update usually starts by itself; otherwise hold MENU and Software update > SD card. On Audi the menu is BACK + upper left and needs developer mode (5F).",
        tr: "Güncelleme genellikle kendiliğinden başlar; yoksa MENU'ye basılı tut ve Yazılım güncelleme > SD kart. Audi'de menü BACK + sol üst tuştur ve geliştirici modu (5F) gerekir.",
      },
      {
        de: "Nach dem Neustart das Telefon anstecken, eine Karte starten und die Kombi-Ansicht mit den Lenkradtasten umschalten; beim iPhone einmal \"Dieses Auto ignorieren\" wählen.",
        en: "After the reboot plug in the phone, start a map and switch the cluster view with the steering-wheel buttons; on iPhone choose \"Forget This Car\" once.",
        tr: "Yeniden başlattıktan sonra telefonu tak, bir harita aç ve direksiyon tuşlarıyla gösterge görünümüne geç; iPhone'da bir kez \"Bu Aracı Unut\" seç.",
      },
    ],
    note: {
      de: "Prüft die Firmware selbst und installiert nur, was passt. CarPlay auf diesen Harman-Geräten ist noch als experimentell markiert.",
      en: "Checks the firmware itself and installs only what fits. CarPlay on these Harman units is still marked experimental.",
      tr: "Yazılımı kendisi kontrol eder ve yalnızca uyanı kurar. Bu Harman ünitelerinde CarPlay hâlâ deneysel olarak işaretli.",
    },
  },
  {
    id: "mhi2-au37x-carplay",
    brand: "audi",
    name: "CarPlay Cockpit (A3 8V / Q2)",
    repo: "chefranov/mhi2-au37x-carplay",
    units: ["MIB2 High (MHI2)", "A3/S3/RS3 8V", "Q2"],
    carplay: true,
    androidAuto: false,
    cluster: true,
    install: ["sd", "enet"],
    licence: "personal",
    spdx: "Custom (no commercial use)",
    needsMfi: false,
    release: "https://github.com/chefranov/mhi2-au37x-carplay/releases/latest",
    steps: [
      {
        de: "Getestet auf MHI2_ER_AU37x_P5089 (A3 8V) und auf dem Q2; auf anderen Ständen bricht der Installer ohne Änderung ab.",
        en: "Tested on MHI2_ER_AU37x_P5089 (A3 8V) and on the Q2; on other builds the installer stops without changes.",
        tr: "MHI2_ER_AU37x_P5089 (A3 8V) ve Q2'de test edildi; başka sürümlerde kurulum değişiklik yapmadan durur.",
      },
      {
        de: "Den Ordner mod über M.I.B. auf eine FAT32-Karte kopieren und mit Run Custom Script starten, dann neu starten.",
        en: "Copy the mod folder via M.I.B. onto a FAT32 card and run it with Run Custom Script, then reboot.",
        tr: "mod klasörünü M.I.B. üzerinden bir FAT32 karta kopyala ve Run Custom Script ile çalıştır, sonra yeniden başlat.",
      },
    ],
    note: {
      de: "Eigene Lizenz: nur kostenlose, private Nutzung. Verkauf oder kostenpflichtige Installation sind nicht erlaubt.",
      en: "Own licence: free, private use only. Sale or paid installation is not allowed.",
      tr: "Kendi lisansı: yalnızca ücretsiz, kişisel kullanım. Satış veya ücretli kurulum yasak.",
    },
  },
  {
    id: "mynbt-id4-apps",
    brand: "bmw",
    name: "CarPlay + Android Auto (NBT iDrive 4)",
    repo: "Kammelleon/myNBT-iD4-Apps",
    units: ["Original NBT (iDrive 4, F-Serie 2013-2016)"],
    carplay: true,
    androidAuto: true,
    cluster: false,
    install: ["enet", "tool"],
    licence: "personal",
    spdx: "GPL-3.0 + PolyForm NC",
    needsMfi: false,
    release: "https://github.com/Kammelleon/myNBT-iD4-Apps/releases/latest",
    steps: [
      {
        de: "Nur originale NBT (iDrive 4), nicht NBT Evo, CIC oder EntryNav. In der HU_NBT-Codierung muss REMOTE_HMI an sein.",
        en: "Original NBT only (iDrive 4), not NBT Evo, CIC or EntryNav. REMOTE_HMI must be on in the HU_NBT coding.",
        tr: "Yalnızca orijinal NBT (iDrive 4), NBT Evo, CIC veya EntryNav değil. HU_NBT kodlamasında REMOTE_HMI açık olmalı.",
      },
      {
        de: "Den myNBT Apps Manager herunterladen, Laptop per ENET-Kabel an den OBD-Anschluss, Zündung an.",
        en: "Download the myNBT Apps Manager, connect the laptop by ENET cable to the OBD port, ignition on.",
        tr: "myNBT Apps Manager'ı indir, dizüstünü ENET kablosuyla OBD soketine bağla, kontak açık.",
      },
      {
        de: "Auto-connect findet das Gerät und öffnet SSH selbst (UDS Seed/Key), kein Feature-Code nötig; dann die App \"Android Auto and CarPlay\" installieren.",
        en: "Auto-connect finds the unit and opens SSH itself (UDS Seed/Key), no feature code needed; then install the \"Android Auto and CarPlay\" app.",
        tr: "Auto-connect üniteyi bulur ve SSH'ı kendisi açar (UDS Seed/Key), feature code gerekmez; sonra \"Android Auto and CarPlay\" uygulamasını kur.",
      },
      {
        de: "Nach dem Neustart das Telefon per gutem Datenkabel an den USB-Anschluss stecken; die erste Verbindung dauert bis zu 3 Minuten.",
        en: "After the reboot plug the phone into the USB port with a good data cable; the first connection takes up to 3 minutes.",
        tr: "Yeniden başlattıktan sonra telefonu iyi bir veri kablosuyla USB'ye tak; ilk bağlantı 3 dakikaya kadar sürer.",
      },
    ],
    note: {
      de: "CarPlay nutzt den Apple-Chip des Geräts, es sind keine eigenen Dateien nötig. Die CarPlay-App selbst (valinet/nbt-aacp) ist PolyForm NC: nur nicht-kommerziell ohne Erlaubnis des Autors.",
      en: "CarPlay uses the unit's own Apple chip, no extra files are needed. The CarPlay app itself (valinet/nbt-aacp) is PolyForm NC: non-commercial only without the author's permission.",
      tr: "CarPlay ünitenin kendi Apple çipini kullanır, ayrı dosya gerekmez. CarPlay uygulamasının kendisi (valinet/nbt-aacp) PolyForm NC: yazarın izni olmadan yalnızca ticari olmayan kullanım.",
    },
    tool: {
      name: "BMW Headunit CarPlay (esysmax, CLI)",
      repo: "kdrcoding/bmw-headunit-carplay",
      host: true,
      actions: [
        {
          action: "check",
          write: false,
          label: { de: "Status prüfen", en: "Check status", tr: "Durumu kontrol et" },
        },
        {
          action: "install",
          write: true,
          label: { de: "CarPlay installieren", en: "Install CarPlay", tr: "CarPlay'i kur" },
        },
      ],
    },
  },
  {
    id: "bmw-cic-mmi",
    brand: "bmw",
    name: "CarPlay (CIC HIGH)",
    repo: "wdijahah/bmw-cic-mmi",
    units: ["CIC HIGH / Professional (iDrive 3)"],
    carplay: true,
    androidAuto: true,
    cluster: false,
    install: ["usb"],
    licence: "open",
    spdx: "GPL-3.0 + PolyForm NC",
    needsMfi: true,
    release: "https://github.com/wdijahah/bmw-cic-mmi/releases/latest",
    steps: [
      {
        de: "Nur CIC HIGH (breiter 8,8-Zoll-Schirm). Im Modul CIC/HU_CIC REMOTE_HMI = aktiv und SVS = aktiv codieren (E-Serie K+DCAN/NCS Expert, F-Serie ENET/E-Sys), alte Codierung vorher sichern.",
        en: "CIC HIGH only (the wide 8.8-inch screen). Code REMOTE_HMI = aktiv and SVS = aktiv in module CIC/HU_CIC (E-series K+DCAN/NCS Expert, F-series ENET/E-Sys); save the old coding first.",
        tr: "Yalnızca CIC HIGH (geniş 8,8 inç ekran). CIC/HU_CIC modülünde REMOTE_HMI = aktiv ve SVS = aktiv kodla (E serisi K+DCAN/NCS Expert, F serisi ENET/E-Sys), önce eski kodlamayı yedekle.",
      },
      {
        de: "Eigene MFi-Dateien bereitlegen (certificate.p7b und identity.pk8); das Projekt liefert keine und Cloud-Diag ebenfalls nicht.",
        en: "Have your own MFi files ready (certificate.p7b and identity.pk8); the project supplies none and Cloud-Diag supplies none either.",
        tr: "Kendi MFi dosyalarını hazır et (certificate.p7b ve identity.pk8); ne proje ne de Cloud-Diag bunları verir.",
      },
      {
        de: "Die Release-Dateien und deine MFi-Dateien auf einen FAT32-USB-Stick legen, in den Handschuhfach-USB stecken und die CIC neu starten; das Menü am Schirm installiert selbst.",
        en: "Put the release files and your MFi files on a FAT32 USB stick, plug it into the glovebox USB port and restart the CIC; the on-screen menu installs it itself.",
        tr: "Release dosyalarını ve MFi dosyalarını bir FAT32 USB belleğe koy, torpido USB'sine tak ve CIC'yi yeniden başlat; ekrandaki menü kendisi kurar.",
      },
    ],
    note: {
      de: "CIC braucht eine eigene Apple-MFi-Identität. Ein fremder oder geleakter Schlüssel wird nicht eingebaut. Ohne eigene Identität zunächst mit NBT und Audi starten.",
      en: "CIC needs its own Apple MFi identity. A third-party or leaked key is not built in. Without your own identity, start with NBT and Audi first.",
      tr: "CIC kendi Apple MFi kimliğini ister. Başkasına ait veya sızdırılmış bir anahtar gömülmez. Kendi kimliğin yoksa önce NBT ve Audi ile başla.",
    },
  },
  {
    id: "bmw-cic-androidauto",
    brand: "bmw",
    name: "Android Auto (CIC HIGH)",
    repo: "josemalm32/bmw-cic-androidauto",
    units: ["CIC HIGH (C1A / C16A)", "E9x", "E60 LCI"],
    carplay: false,
    androidAuto: true,
    cluster: false,
    install: ["usb"],
    licence: "personal",
    spdx: "PolyForm NC 1.0.0",
    needsMfi: false,
    release: "https://github.com/josemalm32/bmw-cic-androidauto/releases/latest",
    steps: [
      {
        de: "Nur CIC HIGH mit CIC-Software C1A oder C16A. Den Inhalt von usb/ auf einen FAT32-Stick kopieren und die eigene Android-Auto-Kopfeinheit-Bescheinigung (AAHU.CRT/AAHU.KEY) hinzufügen.",
        en: "CIC HIGH with CIC software C1A or C16A only. Copy the contents of usb/ onto a FAT32 stick and add your own Android Auto head-unit certificate (AAHU.CRT/AAHU.KEY).",
        tr: "Yalnızca C1A veya C16A yazılımlı CIC HIGH. usb/ içeriğini bir FAT32 belleğe kopyala ve kendi Android Auto kafa ünitesi sertifikanı (AAHU.CRT/AAHU.KEY) ekle.",
      },
      {
        de: "Den Stick einstecken und die CIC neu starten; der Installer läuft nur beim Start und startet die CIC danach selbst neu.",
        en: "Insert the stick and restart the CIC; the installer runs at boot only and restarts the CIC itself afterwards.",
        tr: "Belleği tak ve CIC'yi yeniden başlat; kurulum yalnızca açılışta çalışır ve CIC'yi sonra kendisi yeniden başlatır.",
      },
    ],
    note: {
      de: "Nur Android Auto, kein CarPlay. PolyForm NC: nicht-kommerziell ohne Erlaubnis des Autors.",
      en: "Android Auto only, no CarPlay. PolyForm NC: non-commercial without the author's permission.",
      tr: "Yalnızca Android Auto, CarPlay yok. PolyForm NC: yazarın izni olmadan ticari olmayan kullanım.",
    },
  },
];

export function projectsFor(brand: Brand): CarPlayProject[] {
  return PROJECTS.filter((p) => p.brand === brand);
}
