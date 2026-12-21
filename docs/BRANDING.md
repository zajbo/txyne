# Your own name, logo and colours

Txyne can look like **your** company's program. The look is stored in a folder inside `branding/`:

```
branding/
  default/        ← the normal Txyne look (do not change)
  init-cz/        ← example: one folder per customer
      brand.toml  ← name and colour
      logo.png    ← logo
```

## Make a new branding (no programming)

1. On the repository page open the folder **branding**.
2. Click **Add file → Create new file**. In the name box type `my-company/brand.toml` (the slash creates the folder).
3. Paste this and change the text between the quotes:

   ```toml
   name    = "My Company"                  # shown at the top of the window
   tagline = "InterGalactic Multi-Purpose-Entity Know-It-All. (Just like your tchyne)"      # shown in About
   accent  = "#F53D05"                     # main colour of buttons (6 characters after #)
   vendor  = "Prepared for My Company"     # optional line in About
   website = "https://www.example.com"
   intro   = "init"                        # optional: animated ]word[ logo (brackets fly in, collide, bounce apart); the word goes between them
   ```
4. Click **Commit changes**.
5. Open the folder `branding/my-company`, click **Add file → Upload files**, drag in your logo and name it exactly **`logo.png`**, then **Commit changes**.
6. Build it: [BUILD.md](BUILD.md), part B – type `my-company` as the branding folder.

## Logo tips

* PNG, **square**, at least 256 × 256 pixels.
* **Transparent background** (the app is dark by default). A logo with a white background will show a white box.
* Simple marks work best; the logo is shown small (about 26 px) at the start of the tab bar.

## What changes

Name in the top bar, window title and tray · logo at the start of the tab bar and in *About* (the window, taskbar and tray icon always stays the Txyne "T") · button/selection colour · the "Prepared for" line in *About*.

## Privacy note

If this repository is **public**, a customer's logo uploaded here is public too. For customer branding use a **private** repository (Settings → General → Danger zone → *Change visibility*) or keep the folder only on your own computer.
