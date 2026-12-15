<div align="center">

# RemotePlayForever

**Steam Remote Play Together dla dowolnej gry.**<br>
Emulatory, GOG, Epic, gry spoza Steama i gry ze Steama, które nigdy tego nie włączyły.

[![Release](https://img.shields.io/github/v/release/KayZedd/remoteplayforever?color=blue)](https://github.com/KayZedd/remoteplayforever/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/KayZedd/remoteplayforever/total?color=brightgreen)](https://github.com/KayZedd/remoteplayforever/releases)
[![CI](https://github.com/KayZedd/remoteplayforever/actions/workflows/ci.yml/badge.svg)](https://github.com/KayZedd/remoteplayforever/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64-lightgrey.svg)](#ograniczenia)

### [⬇ Pobierz instalator](https://github.com/KayZedd/remoteplayforever/releases/latest)

[English](README.md) | Polski

<img src="docs/img/launch-pl.png" alt="RemotePlayForever: zakładka Uruchom grę z wybraną grą ze Steama" width="720">

</div>

Wybierz grę, kliknij uruchom, wyślij link. Znajomy dołącza ze Steama albo z darmowej aplikacji **Steam Link** (PC, Mac, Linux, Android, iOS, TV) i nie potrzebuje ani gry, ani mocnego komputera.

- **Bez gry-dawcy.** Nic nie trzeba mieć ani ustawiać w Steamie.
- **Nic nie jest zmieniane w folderze gry.**
- **Pady gości działają** także w grach spoza Steama, przez overlay Steama i Steam Input.
- **Odporne na aktualizacje Steama.** Wewnętrzne metody Steama są wyszukiwane po nazwie w czasie działania, nie po zaszytych offsetach.
- **Jedno kliknięcie na każdego kolejnego gościa.** Przełączniki klawiatury, myszy i pada dla gości na żywo.
- Interfejs po polsku i po angielsku.

## Z czym działa

| Źródło | Na przykład | Goście widzą |
|---|---|---|
| Emulatory | Ryujinx, forki Yuzu, RetroArch, PCSX2, Dolphin, Cemu | Twój pulpit |
| GOG, Epic, itch.io, dowolny `.exe` | wszystko, co startuje z `.exe` | Twój pulpit |
| Gry ze Steama bez Remote Play Together | dowolna zainstalowana gra ze Steama | Okno gry |
| Gry ze Steama z Remote Play Together | też działa, z kolejnymi gośćmi i kontrolą wejścia | Okno gry |

Uruchomić można wszystko, co startuje z `.exe`. Gry, w które ktoś faktycznie grał, są na [liście zgodności](docs/COMPATIBILITY.md). Grałeś w coś? [Zgłoś to](https://github.com/KayZedd/remoteplayforever/issues/new?template=game_report.yml).

## Szybki start

1. Uruchom **Steam** i zaloguj się.
2. [Zainstaluj](https://github.com/KayZedd/remoteplayforever/releases/latest) i uruchom **RemotePlayForever**. Bez instalacji? Pobierz `remoteplayforever-X.Y.Z-portable.exe` z tej samej strony i uruchom z dowolnego miejsca (bez skrótu w menu Start i opcji pod prawym przyciskiem).
3. W **Bibliotece** wybierz grę albo dodaj dowolny `.exe` przyciskiem **Dodaj grę**, potem kliknij **Rozpocznij wspólną sesję** (albo kliknij dwukrotnie okładkę). Przycisk odświeżania obok **Dodaj grę** czyta Steam ponownie po instalacji gry, bez restartu aplikacji. Mysz nie jest potrzebna: strzałki albo krzyżak i lewa gałka pada przesuwają po grach, Enter albo A uruchamia, Esc albo B cofa, Ctrl+F przechodzi do wyszukiwania, F5 odświeża. Pad jest czytany tylko, gdy okno jest na wierzchu i nie trwa sesja (pady gości też trafiają do hosta jako pady). W sekcji **Szczegóły gry i argumenty** znajdziesz ścieżkę pliku i opcję utworzenia skrótu na pulpicie. Często używane argumenty zapiszesz przyciskiem **+** obok pola i wybierzesz potem z listy pod nim. Biblioteka to siatka okładek z wyszukiwaniem, filtrami, widokiem listy i trzema porządkami (ostatnie, A-Z, najdłużej grane według czasu gry w Steam); gwiazdka przypina ulubione na górze. Okładka to obraz wybrany ikoną palety, a bez niego własna grafika ustawiona w Steam (także dla gier spoza Steam dodanych do Steam), a potem pamięć podręczna biblioteki Steam; gra bez okładki dostaje monochromatyczną grafikę z inicjałami i ikoną, jeśli jest dostępna.
4. Zaproś znajomych: wybierz ich w sekcji **Zaproś znajomych ze Steam** obok gry, posortowanych według tego, kto gra, jest dostępny, zaraz wraca albo jest niedostępny (zaproszenie trafia na ich czat Steam), otwórz okno zaproszeń Steam albo wyślij **link dla gościa**, który po kilku sekundach od startu jest w schowku.
5. Zamknij grę albo kliknij **Zakończ sesję**, żeby rozłączyć gości.

Panel sesji pokazuje link, przycisk **Kolejny gość** (jeden link to jedna osoba) i przełączniki klawiatury, myszy i pada gości na żywo. Podczas sesji aplikacja ma ikonę w zasobniku: przycisk minimalizacji w panelu (albo **Chowaj okno do zasobnika, gdy gra startuje** w Ustawieniach) chowa okno, kliknięcie ikony je przywraca, a **Ctrl+Alt+I** z dowolnego miejsca, także z gry, kopiuje link dla kolejnego gościa i potwierdza to powiadomieniem. Zakończone sesje są zapamiętywane dla każdej gry (kiedy, jak długo, kto dołączył); panel gry pokazuje trzy ostatnie, a gdy ostatni goście są znajomymi ze Steam, **Zagraj ponownie z ...** uruchamia grę i zaprasza ich, gdy tylko sesja wystartuje. Czas sesji liczy się też jako czas gry dla gier spoza Steam.

Plik `.exe` gry możesz też przeciągnąć na okno albo wcisnąć Enter w polu ścieżki.

Aplikacja ma stały ciemny motyw. Biały przełącznik z suwakiem po prawej oznacza włączenie, a szary z suwakiem po lewej wyłączenie. Filtry biblioteki są w bocznym menu. Przed startem sprawdź, co zobaczą goście, szczególnie gdy włączone jest awaryjne udostępnianie pulpitu. Aby ograniczyć ruch, wyłącz efekty animacji w ustawieniach dostępności Windows i uruchom aplikację ponownie. W trybie `--demo` przykładowe linki nie trafiają automatycznie do schowka.

Język (przy pierwszym starcie zgodny z Windows), domyślne uprawnienia gości, kopiowanie linku do schowka i sprawdzanie aktualizacji są na zakładce **Ustawienia**. Sprawdzanie to jedno anonimowe zapytanie do github.com przy starcie, można je wyłączyć. W **Ustawienia > Strumieniowanie** są bitrate hosta na gościa i **Jakość obrazu dla gości** (Wybiera gość / Szybka / Zrównoważona / Piękna): stała jakość obowiązuje wszystkich przez całą sesję i blokuje wybór w nakładce gości.

<details>
<summary><b>Więcej screenów</b></summary>
<br>

| Gry ze Steam | Wbudowany poradnik | Ustawienia |
|---|---|---|
| <img src="docs/img/steam-games-pl.png" alt="Zakładka Gry ze Steam" width="280"> | <img src="docs/img/guide-pl.png" alt="Zakładka Poradnik" width="280"> | <img src="docs/img/settings-pl.png" alt="Zakładka Ustawienia" width="280"> |

</details>

## FAQ

**Czy znajomy musi mieć grę?** Nie. Wystarczy konto Steam albo darmowa aplikacja Steam Link. Gra działa na Twoim PC i jest do niego streamowana.

**Czy to bezpieczne? Dostanę bana?** Aplikacja nie czyta ani nie zapisuje pamięci gry i nie dotyka jej plików. Przy grach spoza Steama ładuje własny `GameOverlayRenderer64.dll` Steama, ten sam overlay, który Steam wkłada do każdej uruchamianej gry. Gry z anty-cheatem na poziomie jądra (EAC, BattlEye, Vanguard) mogą mimo to nie zaakceptować nietypowego uruchomienia, więc nie używaj tego z rywalizacyjnymi grami online. Bez gwarancji: aplikacja korzysta z nieudokumentowanych mechanizmów Steama.

**Windows pokazuje "System Windows ochronił ten komputer" (SmartScreen).** Wydania nie są jeszcze podpisane certyfikatem, więc świeżo pobrany plik jest dla SmartScreen nieznany. Zweryfikuj plik ([Weryfikacja pobranego pliku](#weryfikacja-pobranego-pliku)), potem **Więcej informacji**, **Uruchom mimo to**. Szczegóły: [SECURITY.md](SECURITY.md).

**Czemu antywirus krzyczy?** Aplikacja podpina się pod Steama i ładuje moduł overlayu do innego procesu, co niektóre silniki heurystyczne oznaczają. Wydania po 0.1.0 są budowane przez [GitHub Actions](.github/workflows/release.yml) z otagowanego commita i ma atestację pochodzenia buildu oraz sumy SHA-256, zobacz [Weryfikacja pobranego pliku](#weryfikacja-pobranego-pliku).

**Pad gościa nic nie robi w grze spoza Steama.** Zobacz [Gra spoza Steama ignoruje pada?](#gra-spoza-steama-ignoruje-pada) niżej. Jednorazowe ustawienie w Shift+Tab.

**Host na Steam Decku / Linuksie / macOS?** Nie. Host musi być na Windows x64. Goście mogą być na dowolnej platformie.

**Coś się zepsuło po aktualizacji Steama.** [Zgłoś problem](https://github.com/KayZedd/remoteplayforever/issues/new?template=bug_report.yml) i wklej tekst z **Ustawienia > Dane > Kopiuj raport diagnostyczny**: wersje aplikacji, Windows i klienta Steam, metody Remote Play znalezione w ostatniej sesji, czy jest 32-bitowy pomocnik nakładki Steama, koniec `logs\streaming_log.txt` Steama i koniec `%LOCALAPPDATA%\RemotePlayForever\launch.log`, z zamaskowanym folderem profilu, SteamID, adresami IP i linkami zaproszeń.

## Jak to działa

Aplikacja podłącza się do uruchomionego, zalogowanego klienta Steam przez `steamclient64.dll` i wywołuje jego wewnętrzny `IClientRemoteClientManager`, ten sam interfejs, którego overlay Steama używa do "Zaproś do Remote Play Together":

1. `BCreateRemotePlayGroup(AppID)` tworzy grupę Remote Play Together dla gry.
2. `BCreateRemotePlayInviteAndSession` tworzy miejsce dla gościa. Bez SteamID zwraca **link z zaproszeniem**; z SteamID znajomego Steam wysyła zaproszenie bezpośrednio do niego. W trakcie sesji lista znajomych, z informacją kto jest dostępny albo w grze, pochodzi z publicznego interfejsu `ISteamFriends` klienta Steam; wcześniej, albo gdy ten interfejs odpowiada nie tak, jak powinien, pokazywane są nazwy zapisane w `localconfig.vdf` zalogowanego konta.
3. `SetPerUser{Keyboard,Mouse,Controller}InputEnabled` daje gościom sterowanie.
4. `DisbandRemotePlayTogetherGroup` rozłącza gości po zamknięciu gry.

Dwa tryby uruchamiania, wybierane automatycznie:

| Gra | Jak startuje | AppID sesji | Goście widzą |
|---|---|---|---|
| Zainstalowana gra ze Steama | Steam uruchamia ją pod **jej własnym AppID** (licencja, DRM i overlay działają normalnie) | AppID gry | Okno gry |
| Gra spoza Steama | Z jej `.exe`, z **overlayem Steama** (Shift+Tab, Steam Input, pady gości) | `480`, tylko jako etykieta; nic nie jest instalowane | **Cały Twój pulpit** |

> Przy grze spoza Steama goście widzą cały pulpit. Zamknij prywatne okna przed wysłaniem linku.
>
> **Eksperymentalne:** Ustawienia > **Udostępniaj tylko okno gry spoza Steam** (albo `--window-stream`) pomija pulpit, a Steam przechwytuje grę przez nakładkę wczytaną do gry. Jeszcze niepotwierdzone: jeśli goście widzą czarny ekran albo brak obrazu, wyłącz to. `launch.log` pokazuje, czy nakładka się wczytała (`overlay: loaded ...`).

Szczegóły techniczne (overlay w grach spoza Steama, odporność na aktualizacje, proces pomocniczy sesji) są w [angielskim README](README.md#how-it-works).

## Goście

- Otwierają link w Steamie albo w aplikacji **Steam Link** (Windows, macOS, Linux, Android, iOS, Android TV).
- Dostają klawiaturę i mysz, a pada, gdy gra go obsługuje (ustawienie **Kontroler dla gości**: automatycznie / włączony / wyłączony). Każda gra może mieć własną klawiaturę, mysz, kontroler i bitrate w sekcji **Goście w tej grze** w jej panelu; **Domyślnie** oznacza wartość z Ustawień.
- Limit klatek streamu ustawia gość: Steam -> Ustawienia -> Remote Play -> zaawansowane ustawienia klienta -> **Limit klatek** (do 240 FPS). Host nie może go podnieść.

### Gra spoza Steama ignoruje pada?

Gra spoza Steama jest rejestrowana pod id `480` (Spacewar), a Steam Input ma dla tego id własne układy: zestaw akcji Spacewar dla padów Xbox i pusty dla DualSense. Żaden nie działa jak zwykły gamepad, więc gra nie widzi wejścia. Jednorazowo:

1. W grze wciśnij **Shift+Tab** i otwórz **Ustawienia kontrolera**.
2. Dla **każdej** zakładki kontrolera (Twojej i każdego gościa) wybierz układ z szablonu **Gamepad**.

Steam zapamiętuje wybór dla danego typu pada. Pady gości pojawiają się na tej liście dopiero po dołączeniu gościa.

## Wiersz poleceń

```bash
# Otwórz okno i od razu uruchom grę z sesją
remoteplayforever.exe --run "C:\Games\MyGame\game.exe"

# To samo w konsoli, bez okna (czeka na zamknięcie gry, wypisuje link)
remoteplayforever.exe --cli --run "C:\Games\MyGame\game.exe"

# Dodatkowe argumenty dla gry
remoteplayforever.exe --run "C:\Emulators\yuzu.exe" --args "-f" "-g" "C:\Roms\game.nsp"

# Menu w konsoli
remoteplayforever.exe --cli

# Lista zainstalowanych gier ze Steama
remoteplayforever.exe --list-games

# Okno z przykładowymi grami i symulowaną sesją (nic nie jest zapisywane ani uruchamiane)
remoteplayforever.exe --demo

# Eksperymentalne, tylko na to uruchomienie: okno gry spoza Steama zamiast pulpitu
remoteplayforever.exe --window-stream --run "C:\Games\game.exe"
```

## Weryfikacja pobranego pliku

Wydania po 0.1.0 są budowane przez GitHub Actions i każdy `.exe` ma atestację pochodzenia buildu. Sprawdzisz ją przez [GitHub CLI](https://cli.github.com/):

```bash
gh attestation verify RemotePlayForever-Setup-X.Y.Z.exe --repo KayZedd/remoteplayforever
```

Albo porównaj SHA-256 z `SHA256SUMS.txt` z tego samego wydania:

```powershell
Get-FileHash .\RemotePlayForever-Setup-X.Y.Z.exe -Algorithm SHA256
```

## Ograniczenia

- Windows x64 z uruchomionym, zalogowanym klientem Steam.
- Gra spoza Steama jest udostępniana jako **cały pulpit**, nie pojedyncze okno (eksperymentalny tryb samego okna jest w Ustawieniach).
- Gra ze Steama startuje z domyślną opcją uruchamiania. Wybranie innego `.exe` z jej folderu (np. loadera modów) i tak uruchamia grę przez Steam.
- Aplikacja korzysta z wewnętrznych mechanizmów Steama. Duża aktualizacja klienta może wymagać nowego wydania. Każda sesja jest logowana do `%LOCALAPPDATA%\RemotePlayForever\launch.log`.
- Możliwe fałszywe alarmy antywirusów, zobacz [FAQ](#faq).
- Projekt niezwiązany z Valve. Używasz na własne ryzyko.

## Budowanie

Instrukcje budowania, CI i wydań są w [angielskim README](README.md#building).

## Podziękowania

- [RemotePlayWhatever](https://github.com/m4dEngi/RemotePlayWhatever) autorstwa m4dEngi: oryginalna technika.
- [RemotePlayForge](https://github.com/okabeeer/RemotePlayForge) autorstwa okabeeer (MIT): wyszukiwanie metod po nazwie i sekwencja grupa -> zaproszenie -> wejście.

## Wesprzyj projekt

Jeśli oszczędziło Ci to kupowania drugiej kopii gry, ⭐ pomaga innym go znaleźć. Zgłoszenia błędów i [raporty zgodności gier](https://github.com/KayZedd/remoteplayforever/issues/new?template=game_report.yml) pomagają jeszcze bardziej.

## Licencja

[MIT](LICENSE). "Steam" i "Remote Play Together" są znakami towarowymi Valve Corporation.
