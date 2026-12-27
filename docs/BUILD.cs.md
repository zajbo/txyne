# Sestavení Txyne bez instalace čehokoli

Program za vás sestaví GitHub na svých počítačích. Vy jen klikáte.
Potřebujete bezplatný účet na GitHubu a přístup k tomuto repozitáři.

## A. Sestavení běžné verze

1. Na stránce repozitáře na GitHubu klikněte na záložku **Actions**.
2. V seznamu vlevo klikněte na **Build Windows exe**.
3. Klikněte na šedé tlačítko **Run workflow** (vpravo). Políčko *Branding folder* nechte `default` a klikněte na zelené **Run workflow**.
4. Počkejte asi 5–8 minut. Žluté kolečko se změní na zelenou fajfku ✅. (Červený křížek ❌ znamená chybu, pošlete screenshot vývojáři.)
5. Klikněte na dokončený běh (jeho název), sjeďte dolů k **Artifacts** a klikněte na **txyne-win64-default**. Stáhne se ZIP. Rozbalte ho – uvnitř je `txyne-<verze>.exe`.

## B. Verze s vlastním logem a barvami

Nejdřív připravte složku s brandingem, viz [BRANDING.cs.md](BRANDING.cs.md). Potom udělejte přesně kroky A1–A5, jen v kroku 3 do políčka *Branding folder* napište **jméno vaší složky** (například `init-cz`).

## C. Vydání nové verze pro tlačítko aktualizace

1. Na stránce repozitáře klikněte na **Releases** → **Draft a new release**.
2. V políčku *Choose a tag* napište nové číslo začínající `v`, například `v0.3.0`, a klikněte na **Create new tag**.
3. Klikněte na **Publish release**.
4. V záložce **Actions** se sama spustí sestavení. Až bude zelené, obnovte stránku vydání – přibudou `txyne-<verze>.exe` a `txyne-<verze>-win64.zip`.
5. Všichni uživatelé Txyne uvidí v *About* tlačítko **⬆ New version 0.3.0**.

> Před vydáním zvyšte číslo v souboru `Cargo.toml` (řádek `version = "0.3.0"`): na GitHubu soubor otevřete, klikněte na ✏️ tužku, přepište číslo a klikněte na **Commit changes**.

## Sestavení na vlastním počítači (pro vývojáře)

```
rustup default stable
cargo build --release
```

Výběr brandingu: `set TXYNE_BRAND=init-cz` (Windows) nebo `TXYNE_BRAND=init-cz cargo build --release` (Linux/macOS). Výsledek: `target\release\txyne.exe`.
