# Interlude

Plays ad spots on a schedule on a venue or event audio PC, ducks or pauses other apps (Spotify by default) during each break, and shows a Behringer/Midas X Air mixer's status. A Windows desktop app built with Tauri; see [docs/SPEC.md](docs/SPEC.md).

## Development

```powershell
cd web; npm install
npm run tauri dev        # starts Vite on :5173 and the app, reloading on changes
```

Debug builds keep their data in `app/data/`.

## License

Proprietary, all rights reserved. See [LICENSE](LICENSE).
