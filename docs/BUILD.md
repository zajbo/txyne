# Build Txyne without installing anything

GitHub builds the program for you on its own computers. You only click.
You need a free GitHub account and access to this repository.

## A. Build a normal version

1. Open the repository page on GitHub and click the **Actions** tab.
2. In the list on the left click **Build Windows exe**.
3. Click the grey **Run workflow** button (right side). Leave *Branding folder* as `default` and click the green **Run workflow**.
4. Wait about 5–8 minutes. A yellow circle turns into a green tick ✅. (Red ❌ means something is wrong, send a screenshot to the developer.)
5. Click the finished run (its title), scroll down to **Artifacts** and click **txyne-win64-default**. A ZIP downloads. Unzip it – `txyne-<version>.exe` is inside.

## B. Build a version with your own logo and colours

First prepare the branding folder, see [BRANDING.md](BRANDING.md). Then do exactly steps A1–A5, but in step 3 type the **name of your branding folder** (for example `init-cz`) into *Branding folder*.

## C. Publish a new version for the update button

1. On the repository page click **Releases** → **Draft a new release**.
2. In *Choose a tag* type a new number that starts with `v`, for example `v0.3.0`, and click **Create new tag**.
3. Click **Publish release**.
4. In the **Actions** tab a build starts by itself. After it turns green, refresh the release page – `txyne-<version>.exe` and `txyne-<version>-win64.zip` are attached.
5. Everybody using Txyne now sees **⬆ New version 0.3.0** in *About*.

> Before publishing, raise the number in the file `Cargo.toml` (line `version = "0.3.0"`) – on GitHub open the file, click the ✏️ pencil, change the number, click **Commit changes**.

## Build on your own computer (developers)

```
rustup default stable
cargo build --release
```

Choose a branding folder: `set TXYNE_BRAND=init-cz` (Windows) or `TXYNE_BRAND=init-cz cargo build --release` (Linux/macOS). Result: `target\release\txyne.exe`.
