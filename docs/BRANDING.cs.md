# Vlastní jméno, logo a barvy

Txyne může vypadat jako program **vaší** firmy. Vzhled je uložený ve složce uvnitř `branding/`:

```
branding/
  default/        ← běžný vzhled Txyne (neměnit)
  init-cz/        ← příklad: jedna složka na zákazníka
      brand.toml  ← jméno a barva
      logo.png    ← logo
```

## Nový branding (bez programování)

1. Na stránce repozitáře otevřete složku **branding**.
2. Klikněte na **Add file → Create new file**. Do políčka pro název napište `moje-firma/brand.toml` (lomítko vytvoří složku).
3. Vložte tento text a změňte, co je mezi uvozovkami:

   ```toml
   name    = "Moje firma"                  # zobrazí se nahoře v okně
   tagline = "InterGalactic Multi-Purpose-Entity Know-It-All. (Just like your tchyne)"      # zobrazí se v About
   accent  = "#F53D05"                     # hlavní barva tlačítek (6 znaků za #)
   vendor  = "Prepared for Moje firma"     # nepovinný řádek v About
   website = "https://www.example.com"
   intro   = "init"                        # nepovinné: animované logo ]slovo[ (závorky se srazí a odrazí); slovo je mezi nimi
   ```
4. Klikněte na **Commit changes**.
5. Otevřete složku `branding/moje-firma`, klikněte na **Add file → Upload files**, přetáhněte logo a pojmenujte ho přesně **`logo.png`**, potom **Commit changes**.
6. Sestavte program: [BUILD.cs.md](BUILD.cs.md), část B – jako složku brandingu napište `moje-firma`.

## Tipy k logu

* PNG, **čtvercové**, alespoň 256 × 256 pixelů.
* **Průhledné pozadí** (program je výchozně tmavý). Logo s bílým pozadím ukáže bílý čtverec.
* Nejlépe jednoduchá značka, logo se zobrazuje malé (asi 26 px) na začátku řádku se záložkami.

## Co se změní

Jméno nahoře, v titulku okna a v liště · logo na začátku řádku se záložkami a v *About* (ikona okna, hlavního panelu a lišty zůstává vždy „T“ Txyne) · barva tlačítek a výběru · řádek „Prepared for“ v *About*.

## Poznámka k soukromí

Pokud je repozitář **veřejný**, je veřejné i logo zákazníka, které do něj nahrajete. Pro zákaznický branding použijte **soukromý** repozitář (Settings → General → Danger zone → *Change visibility*) nebo složku nechte jen na svém počítači.
