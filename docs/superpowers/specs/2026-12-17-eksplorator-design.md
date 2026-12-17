# Eksplorator plików — projekt (design)

Data: 2026-12-17 · Nazwa robocza: **(do ustalenia)** · Platforma: Windows 10/11 (x64)

## Po co i dlaczego
Szefuncio chce własny, alternatywny eksplorator plików dla Windowsa: tak lekki i tak szybki, jak się da.
Inspiracja: Arke (github.com/Koimsurai/Arke, Rust + GPUI) — wygląd Arke mu się podoba i Arke jest wyraźnie
szybszy od systemowego Eksploratora, więc ten poziom jest osiągalny. Różnica ma polegać na **dużo większej
customizacji** (wyglądu i układu) oraz na **rozmiarach folderów** pokazywanych tak jak rozmiary plików —
systemowy Eksplorator tego nie robi.

## Cele
1. **Szybkość ponad wszystko.** Okno nigdy nie zamarza: listowanie, sortowanie, liczenie rozmiarów, szukanie
   i operacje na plikach poza wątkiem UI. Kopiowanie / wklejanie / przenoszenie / usuwanie wyraźnie szybsze
   niż w systemowym Eksploratorze (punkt odniesienia z README Arke: 20 000 plików do Kosza w ~0,2 s vs 47 s).
2. **Lekkość.** Jeden mały .exe, niskie zużycie RAM w spoczynku, szybki start.
3. **Wygląd w duchu Arke** (ciemny, nowoczesny, pionowy sidebar), ale własny — bez kopiowania kodu ani grafik.
4. **Customizacja jako kluczowa funkcja**, dwa obszary:
   - wygląd: motywy (jasny/ciemny/własne), kolor akcentu, kolory, zaokrąglenia, odstępy, czcionka i rozmiar,
     tło (tint/obraz), gęstość listy;
   - układ: które panele są widoczne, kolejność i położenie sekcji sidebara, przyciski paska narzędzi,
     kolumny w widoku szczegółów; skróty klawiszowe do zmiany.
   Zmiany widoczne na żywo, zapisywane w pliku ustawień, który da się też edytować ręcznie.
5. **Rozmiary folderów** w kolumnie „Rozmiar”, liczone w tle i pojawiające się na bieżąco.

## Nie-cele (na teraz)
- Wersje na macOS/Linux.
- Zastąpienie Eksploratora jako domyślnej powłoki systemu (otwieranie folderów z innych aplikacji) — później.
- Archiwa jako foldery, SFTP/WebDAV, telefony, OneDrive-status — później lub wcale.

## Anty-cele (porażka, nawet jeśli „działa”)
- UI zacina się albo czeka na dysk/sieć.
- Operacje na plikach wolniejsze niż w systemowym Eksploratorze.
- Utrata danych: niedokończone kopiowanie zostawiające uszkodzone pliki, usuwanie bez Kosza bez wyraźnej zgody.
- Customizacja, która spowalnia aplikację albo psuje się po aktualizacji ustawień.
- Kod skopiowany z Arke (licencja AGPL-3.0 — wymusiłaby AGPL na tym projekcie).

## Ograniczenia
- Rust (stabilny toolchain), GPUI z crates.io (Apache-2.0, od v0.3.0 samodzielny projekt, Windows first-class).
  GPUI jest przed 1.0 → przypinamy dokładną wersję.
- Komponenty UI: dopuszczalne gpui-component / gpui-kit (Apache-2.0), jeśli przyspieszą pracę; motyw i tak własny.
- API Windows przez crate `windows` (IFileOperation, Shell, Kosz, ikony).
- Licencje zależności zgodne z wybraną licencją projektu (domyślnie MIT/Apache — do potwierdzenia).

## Podejścia (rozważone)
1. **GPUI** — rendering na GPU, płynność przy ogromnych listach, dowód w postaci Arke, że daje się osiągnąć ten
   wygląd. Minus: mało dokumentacji, API się zmienia, długa pierwsza kompilacja. **Wybrane przez Szefuncia.**
2. egui — najprostsze, ale wygląd „narzędziowy”, trudno o dopracowanie Arke.
3. Czyste Win32/Direct2D — najmniej RAM, ale każdy element i customizacja ręcznie; miesiące pracy.

## Ustalenia Szefuncia
- Wygląd jak Arke + więcej customizacji.
- Rust, GPUI.
- Układ: pionowy sidebar (ulubione, dyski, ostatnie), pasek ścieżki z możliwością wpisania, lista plików;
  układ ma być customizowalny.
- Maksymalna szybkość, w tym szybsze kopiowanie/wklejanie/przenoszenie.
- Rozmiary folderów.

## Zakres wersji 1 (propozycja Claude'a, zaakceptowana w zarysie)
- Przeglądanie: lista szczegółów z wirtualnym przewijaniem (100k+ plików bez lagów), sortowanie, ikony plików.
- Karty (w sidebarze, jak w Arke/Zenie).
- Pasek ścieżki: klikalne segmenty + tryb wpisywania, wstecz/dalej/w górę.
- Operacje: kopiuj, wytnij, wklej, usuń do Kosza, trwałe usunięcie (z potwierdzeniem), zmień nazwę, nowy folder;
  kolejka zadań w tle z postępem i anulowaniem.
- Szybkie filtrowanie w bieżącym folderze (piszesz → filtruje).
- Rozmiary folderów (tryb podstawowy, patrz niżej).
- Motywy + edytor wyglądu i układu na żywo, skróty klawiszowe do zmiany.
- Otwieranie plików domyślną aplikacją, „Pokaż menu Windows” (pełne menu kontekstowe powłoki).
- **Współpraca z innymi programami (decyzja Szefuncia):** systemowy schowek w obie strony (CF_HDROP +
  „Preferred DropEffect” dla wytnij) oraz przeciąganie plików na zewnątrz (DoDragDrop) i do środka
  (IDropTarget) — pulpit, Discord, przeglądarka, systemowy Eksplorator.

## Później (v2+)
Podgląd (Spacja), widok podzielony / dwa panele, miniatury, widok ikon/kolumn, cofnij/ponów, wyszukiwanie
w całym komputerze z indeksem, tryb turbo rozmiarów (MFT), zmiana nazw wsadowo, archiwa.

## Szczegóły kluczowych mechanizmów
### Rozmiary folderów
- **Tryb podstawowy (v1):** wielowątkowy skan w tle (`FindFirstFileExW` z `FindExInfoBasic` +
  `FIND_FIRST_EX_LARGE_FETCH`), najpierw foldery widoczne na ekranie, wynik spływa do UI na bieżąco.
  Cache w pamięci i na dysku; unieważnianie przez obserwowanie zmian (`ReadDirectoryChangesW`) i mtime.
  Kolumna pokazuje „liczenie…” do czasu wyniku.
- **Kiedy liczyć (decyzja Szefuncia):** automatycznie wszędzie, z wyjątkami: dyski sieciowe, wymienne (USB)
  i katalog główny dysku systemowego tylko na kliknięcie/skrót. Wyjątki do zmiany w ustawieniach.
  Skan o niskim priorytecie I/O, anulowany przy wyjściu z folderu.
- **Tryb turbo (v2, opcjonalny):** odczyt MFT NTFS (jak WizTree) — cały dysk w sekundy, wymaga uprawnień
  administratora; tylko NTFS.
- Rozmiar = suma rozmiarów logicznych plików (opcja: rozmiar na dysku). Linki symboliczne / punkty połączenia
  nie są śledzone (brak pętli i podwójnego liczenia).

### Szybkie operacje na plikach
- Usuwanie do Kosza i operacje wsadowe przez `IFileOperation` jednym wywołaniem dla całej grupy
  (zamiast plik po pliku), z wyłączonym systemowym UI i własnym paskiem postępu.
- Kopiowanie/przenoszenie w obrębie tego samego woluminu = rename (natychmiast); między woluminami
  — `CopyFileExW`/IFileOperation w tle, z postępem, pauzą i anulowaniem.
- Wszystko w osobnych wątkach; UI dostaje tylko zdarzenia postępu.
- **Poprzeczka (decyzja Szefuncia):** v1 = „nigdy wolniej niż Eksplorator + zero zacięć” na mechanizmach
  systemowych. Własny silnik kopiowania (równoległe małe pliki itp.) — możliwy później, gdy reszta działa.

### Listowanie
- Wątek tła czyta katalog porcjami, UI pokazuje pierwsze wyniki natychmiast; sortowanie w tle.
- Ikony z cache per rozszerzenie (ikony indywidualne .exe/.lnk ładowane leniwie).
- Dyski sieciowe/offline: timeout, nigdy nie blokuje UI.

### Customizacja
- Plik ustawień (TOML) w `%APPDATA%\<nazwa>\`; motywy jako osobne pliki, które można dzielić.
- Każdy element UI bierze kolory/odstępy/zaokrąglenia z tokenów motywu → zmiana na żywo bez restartu.
- Edytor układu: przeciąganie sekcji sidebara i przycisków paska, ukrywanie, wybór kolumn.

## Kryteria sukcesu (do zmierzenia na komputerze Szefuncia)
- Folder 100 000 plików: pierwsze pozycje widoczne < 100 ms, cała lista < 1 s.
- 20 000 plików do Kosza: rząd wielkości szybciej niż Eksplorator.
- RAM w spoczynku: cel < 100 MB.
- Zero zamrożeń UI > 50 ms podczas operacji w tle.

## Decyzje Claude'a (do sprawdzenia przez Szefuncia)
- **Budowanie i testy:** kod powstaje w folderze projektu na komputerze Szefuncia; Szefuncio kompiluje
  i uruchamia lokalnie (`cargo run --release`) i zgłasza wrażenia/wyniki. Dodatkowo GitHub Actions na
  Windows do automatycznego sprawdzania kompilacji i testów.
- **Lokalizacje:** v1 przegląda prawdziwy system plików (szybkie Win32). „Ten komputer” = własna lista dysków;
  „Ostatnie” w sidebarze = historia tej aplikacji. Kosz jako przeglądalne miejsce i inne wirtualne lokalizacje
  Windows — v2.
- **Licencja:** MIT (do zmiany).

## Zostawione budowniczemu
Struktura modułów, wybór konkretnych crate'ów pomocniczych, format cache rozmiarów, wygląd szczegółowy
(w duchu Arke, z oceną Szefuncia po pierwszym działającym ekranie), sposób testów wydajności.
