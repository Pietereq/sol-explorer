<p align="center">
  <img src="docs/banner.svg" alt="Sol Explorer" width="100%">
</p>

<p align="center">
  <a href="../../releases/latest"><img alt="Pobierz" src="https://img.shields.io/github/v/release/Pietereq/sol-explorer?label=pobierz&color=ff9f43&style=for-the-badge"></a>
  <img alt="Windows 10/11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?style=for-the-badge&logo=windows">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-GPUI-b7410e?style=for-the-badge&logo=rust">
  <a href="LICENSE"><img alt="MIT" src="https://img.shields.io/badge/licencja-MIT-3da639?style=for-the-badge"></a>
</p>

**Sol Explorer** to lekki i bardzo szybki eksplorator plików dla Windows, alternatywa dla systemowego Eksploratora.
Dysk i sieć czyta w tle, więc okno się nie zacina, folder ze 100 000 plików otwiera się w ułamku sekundy, a rozmiary
folderów widać tak samo jak rozmiary plików. Napisany w Rust, z interfejsem renderowanym na GPU (GPUI).

Interfejs po polsku i angielsku. *The interface is available in Polish and English (Settings → General).*

<p align="center">
  <img src="docs/zrzut-jasny.png" alt="Sol Explorer: lista plików, karty i ulubione" width="49%">
  <img src="docs/zrzut-ciemny.png" alt="Sol Explorer: ciemny motyw i widok ikon" width="49%">
</p>

## ⬇️ Pobierz

Wejdź w **[Releases](../../releases/latest)** i pobierz:

| Plik | Co to jest |
|------|------------|
| `SolExplorer-<wersja>-setup.exe` | **Instalator** (zalecany). Bez uprawnień administratora, instaluje do `%LOCALAPPDATA%\Programs\Sol Explorer`, dodaje skrót do menu Start, odinstalowanie w Ustawieniach Windows → Aplikacje. |
| `SolExplorer-<wersja>-portable.exe` | Sam program, bez instalacji. |

Windows SmartScreen może ostrzec przy pierwszym uruchomieniu, bo program nie jest podpisany certyfikatem:
kliknij **Więcej informacji → Uruchom mimo to**.

### 🔄 Aktualizacje

Zainstalowany Sol Explorer sam sprawdza przy starcie i raz dziennie, czy na GitHubie jest nowa wersja.
Jeśli jest, na dole okna pojawia się pasek **Zainstaluj**: program pobiera instalator, porównuje jego sumę
SHA-256 z tą, którą podaje GitHub, czeka na koniec kopiowania i dopiero wtedy aktualizuje się i uruchamia ponownie. Ręcznie: **Ustawienia → Integracja → Aktualizacje → Sprawdź teraz**.

## ✨ Funkcje

| | |
|---|---|
| 🔎 **Szybkie wyszukiwanie** | `Ctrl+Shift+F`: wyniki z dysków lokalnych w trakcie pisania. Indeks powstaje przy pierwszym uruchomieniu i jest aktualizowany na bieżąco, dopóki program działa. Filtry `ext:pdf`, `size:>10mb`, `data:tydzień`, `typ:folder`, `*.jpg`; wszystkie wyniki jako karta. Pole szukania u góry (`Ctrl+F`) przeszukuje też podfoldery otwartego folderu, z kolumną „Lokalizacja” (przycisk obok pola to wyłącza). |
| 👁️ **Szybki podgląd** | `Spacja`: duży podgląd obrazu, tekstu lub szczegółów; strzałki przechodzą dalej. |
| 🗂️ **Karty** | Pionowe karty w pasku bocznym, `Ctrl+Shift+T` przywraca zamkniętą, duplikowanie, przeniesienie do nowego okna. |
| 🪟 **Dwa panele** | `Ctrl+Shift+D`; `Shift+F5` kopiuje, `Shift+F6` przenosi do drugiego panelu. |
| 🌳 **Drzewo folderów** | Pod dyskami, samo rozwija się do otwartego folderu. |
| 🏷️ **Kolorowe tagi** | Na plikach i folderach, z listą w pasku bocznym; idą za plikiem przy zmianie nazwy i przenoszeniu. |
| ✏️ **Masowa zmiana nazw** | `F2` przy kilku plikach: szablon `{name}` `{n}` `{date}` `{ext}`, znajdź i zamień, wielkość liter, podgląd na żywo. |
| 📦 **Kolejka kopiowania** | Pauza i wznawianie, konflikty raz dla wszystkich, ponowienie po błędzie, prędkość, „kto blokuje plik” z zamykaniem programu. |
| ↩️ **Cofanie i ponawianie** | `Ctrl+Z` cofa przenoszenie, kopiowanie, usuwanie do Kosza i zmiany nazw, `Ctrl+Y` ponawia. |
| 🧾 **Raport i sprawdzanie kopii** | Po kopiowaniu widać, co pominięto i dlaczego. W ustawieniach (Ogólne) można włączyć porównywanie każdej kopii z oryginałem. |
| ⚠️ **Konflikty jak w Windows** | Kopiowanie lub przenoszenie na istniejące nazwy pyta o każdy plik (rozmiar i data obu wersji, który nowszy): **Zastąp** (stary do Kosza), **Pomiń**, **Zachowaj oba**, **Tylko nowsze**, plus „zastosuj do wszystkich”. Folder trafiający na folder o tej samej nazwie jest scalany. |
| 📂 **Wybieranie plików dla innych programów** | Gdy program pokazuje okno „Otwórz / Zapisz jako / Wybierz folder”, `Ctrl+Alt+O` otwiera Sol Explorer w trybie wyboru; wskazany plik (lub kilka z jednego folderu) sam wpisuje się w tamto okno. Bez wstrzykiwania kodu do innych programów, więc bezpieczne także w grach z anty-cheatem. Nie działa z oknami UWP. |
| 🗜️ **Archiwa** | ZIP, RAR, 7z, tar (`.tar.gz`, `.tgz`, `.tar.bz2`, `.tar.xz`, `.tar.zst`) oraz `.gz`, `.bz2`, `.xz`, `.zst`: wchodzenie do archiwum dwuklikiem jak do folderu i wypakowywanie z menu prawego przycisku (**Wypakuj tutaj**, **Wypakuj do „nazwa\\”**, do drugiego panelu, **Wypakuj do…**), z paskiem postępu, pauzą i anulowaniem. |
| 🧬 **Duplikaty i porównanie** | Wyszukiwanie identycznych plików (po zawartości) i porównywanie dwóch folderów. |
| 📏 **Rozmiary folderów** | Liczone w tle, najpierw dla widocznych wierszy; dyski sieciowe i wymienne na żądanie. |
| 🎨 **Wygląd** | Kilkanaście motywów (także szklane i OLED), edytor wyglądu i układu, widoki jak w Windows, grupowanie, okienko podglądu. |
| ⌨️ **Skróty i mysz** | Zgodne z Eksploratorem Windows i do zmiany w ustawieniach; boczne przyciski myszy cofają i idą dalej; wycięte pliki są półprzezroczyste do wklejenia. |
| ♿ **Klawiatura i czytniki ekranu** | `Tab` przechodzi przez przyciski i pola, a lista, okna i przyciski mają opisy dla Narratora i NVDA. |
| 🪄 **Integracja z Windows** | Foldery i `Win+E` mogą otwierać Sol Explorer; pełne menu kontekstowe Windows, schowek i przeciąganie do innych programów. |

Wygląd inspirowany [Arke](https://github.com/Koimsurai/Arke), ale to w całości własny kod: nic nie jest skopiowane z Arke.

## 🚀 Nowe wydanie (dla autora)

1. Podbij `version` w `Cargo.toml` (np. `0.4.2`) i wyślij na `main`.
2. Workflow **Wydanie** sam zauważy nową wersję, uruchomi wszystkie testy (także integracji z Windows), zbuduje program i instalator (Inno Setup),
   utworzy tag `v0.4.2` i opublikuje wydanie w Releases. Można go też uruchomić ręcznie
   (Actions → Wydanie → Run workflow).
3. Zainstalowane kopie zaproponują aktualizację same.

Instalator lokalnie: `cargo build --release -p ek-app`, potem
`iscc /DAppVersion=0.4.2 installer\sol-explorer.iss`.

## 🛠️ Budowanie ze źródeł

### Wymagania

- Windows 10 lub 11, x64.
- Najnowszy stabilny Rust. GPUI wymaga świeżego kompilatora, więc przed budowaniem:

  ```
  rustup update stable
  ```

### Budowanie i uruchamianie

```
cargo run --release -p ek-app
```

Gotowy plik: `target\release\eksplorator.exe` (nazwa pliku programu zostaje, żeby nie gubić ustawień). Pierwsza kompilacja trwa kilka minut.

Testy:

```
cargo test --workspace
cargo test -p ek-shell -- --ignored   # testy dymne integracji z Windows
```

`ek-core` (logika bez interfejsu) kompiluje się i testuje także na Linuksie: `cargo test -p ek-core`.

Struktura:

| Crate     | Zawartość                                                                   |
|-----------|-----------------------------------------------------------------------------|
| `ek-core` | listowanie, sortowanie, filtr, rozmiary folderów, kolejka operacji, ustawienia |
| `ek-shell` | integracja z Windows: schowek, Kosz, ikony, menu powłoki, przeciąganie        |
| `ek-app`  | okno GPUI, plik wykonywalny `eksplorator`                                   |

## Skróty klawiszowe

Domyślne, zgodne z systemowym Eksploratorem:

| Akcja                         | Nazwa w ustawieniach | Skrót                   |
|-------------------------------|----------------------|-------------------------|
| Kopiuj                        | `copy`               | Ctrl+C                  |
| Wytnij                        | `cut`                | Ctrl+X                  |
| Wklej                         | `paste`              | Ctrl+V                  |
| Usuń do Kosza                 | `delete`             | Delete                  |
| Usuń trwale                   | `delete_permanent`   | Shift+Delete            |
| Zmień nazwę                   | `rename`             | F2                      |
| Nowy folder                   | `new_folder`         | Ctrl+Shift+N            |
| Nowa karta                    | `new_tab`            | Ctrl+T                  |
| Zamknij kartę                 | `close_tab`          | Ctrl+W                  |
| Następna karta                | `next_tab`           | Ctrl+Tab                |
| Poprzednia karta              | `prev_tab`           | Ctrl+Shift+Tab          |
| Wstecz                        | `back`               | Alt+Lewo, Backspace     |
| Dalej                         | `forward`            | Alt+Prawo               |
| W górę                        | `up`                 | Alt+Góra                |
| Odśwież                       | `refresh`            | F5                      |
| Pasek ścieżki (wpisywanie)    | `focus_path`         | Ctrl+L, Alt+D           |
| Filtr                         | `focus_filter`       | Ctrl+F, Ctrl+E          |
| Zaznacz wszystko              | `select_all`         | Ctrl+A                  |
| Pokaż/ukryj ukryte pliki      | `toggle_hidden`      | Ctrl+H                  |
| Ustawienia                    | `open_settings`      | Ctrl+,                  |
| Policz rozmiary folderów      | `compute_sizes`      | Ctrl+Shift+S            |
| Przywróć zamkniętą kartę      | `reopen_tab`         | Ctrl+Shift+T            |
| Duplikuj kartę                | `duplicate_tab`      | Ctrl+Shift+K            |
| Dwa panele                    | `toggle_dual_pane`   | Ctrl+Shift+D            |
| Kopiuj do drugiego panelu     | `copy_to_other`      | Shift+F5                |
| Przenieś do drugiego panelu   | `move_to_other`      | Shift+F6                |
| Szukaj na wszystkich dyskach  | `global_search`      | Ctrl+Shift+F            |
| Cofnij ostatnią operację      | `undo`               | Ctrl+Z                  |
| Ponów cofniętą operację       | `redo`               | Ctrl+Y, Ctrl+Shift+Z    |
| Kopiuj ścieżkę                | `copy_path`          | Ctrl+Shift+C            |
| Otwórz terminal tutaj         | `open_terminal`      | Ctrl+Shift+O            |
| Mapa rozmiarów folderu        | `disk_map`           | Ctrl+Shift+M            |

Stałe (nie zmienia się ich w ustawieniach): `Spacja` szybki podgląd, `Enter` otwórz, `Tab` / `Shift+Tab` następny
i poprzedni przycisk lub pole, `Ctrl` + kółko myszy zmienia wielkość ikon. Przeciąganie z `Ctrl` kopiuje,
z `Shift` przenosi, z `Alt` tworzy skrót.

Skróty zmienia się w ustawieniach (Ctrl+, → Skróty) albo w pliku `settings.toml`, w sekcji `[keymap]`:

```toml
[keymap]
copy = ["ctrl-c"]
focus_path = ["ctrl-l", "alt-d"]
compute_sizes = []        # pusta lista = brak skrótu
```

Akcje, których nie ma w pliku, zachowują skróty domyślne.

## Ustawienia i motywy

- Ustawienia: `%APPDATA%\Eksplorator\settings.toml` (folder ma starą nazwę roboczą projektu)
- Motywy: `%APPDATA%\Eksplorator\themes\*.toml`

- Dziennik błędów: `%APPDATA%\Eksplorator\dziennik.txt` (awarie i nieudane operacje; zostaje na tym komputerze)

Ustawienia i motywy można edytować ręcznie. Uszkodzony `settings.toml` nie blokuje startu: jest przenoszony do
`settings.toml.bak`, aplikacja startuje z ustawieniami domyślnymi i pokazuje ostrzeżenie. Nieznane pola są
pomijane, brakujące dostają wartości domyślne.

Motyw wybiera się po nazwie (`theme = "Noc"` w `settings.toml`). Własny motyw to plik w folderze `themes`.
Kolory w formacie `"#rrggbb"` lub `"#rrggbbaa"`, rozmiary w pikselach:

```toml
name = "Mój motyw"
radius = 6.0
spacing = 8.0
font_family = "Segoe UI"
font_size = 13.0
row_height = 28.0
# background_image = "C:\\Users\\ja\\Pictures\\tapeta.jpg"
# background_tint = "#13161ccc"

[colors]
bg = "#13161c"
bg_elevated = "#1b1f27"
sidebar = "#0f1217"
text = "#e2e6ed"
text_muted = "#8b94a3"
accent = "#5aa2f7"
accent_text = "#0b1018"
border = "#262c37"
selection = "#213552"
hover = "#1c212a"
danger = "#ef6f6c"
```

Wbudowane motywy leżą w `crates/ek-core/assets/themes/` i są dobrym punktem wyjścia.

## Testy wydajności

Cele: folder ze 100 000 plików — pierwsze pozycje < 100 ms, cała lista < 1 s.

```
cargo run --release -p ek-core --example bench_listing            # 100 000 plików
cargo run --release -p ek-core --example bench_listing -- 20000   # inna liczba plików
cargo run --release -p ek-core --example bench_sizes -- C:\Users  # rozmiar folderu
```

`bench_listing` tworzy pliki w folderze tymczasowym (usuwanym na koniec), mierzy czas pierwszej porcji
i całej listy i wypisuje OK albo ZA WOLNO. `bench_sizes` liczy rozmiar podanego folderu tym samym
silnikiem co aplikacja i wypisuje wynik oraz czas.

## Licencja

MIT.
