Both assets come from the original MPC-HC icon. To regenerate from the root of the repository with Pillow installed:

```sh
cp src/mpc-hc/res/icon.ico rust/crates/mpc-app/assets/mpc-hc.ico
python3 -c 'from PIL import Image; from pathlib import Path; p = Path("rust/crates/mpc-app/assets"); p.joinpath("mpc-hc-48.rgba").write_bytes(Image.open(p / "mpc-hc.ico").ico.getimage((48, 48)).convert("RGBA").tobytes())'
```

The raw file stores straight-alpha RGBA8 pixels, left to right and top to bottom.
