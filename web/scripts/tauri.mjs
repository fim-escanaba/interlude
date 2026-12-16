// Runs the Tauri CLI from web/ against the Rust crate in ../app, which the CLI
// wouldn't find on its own: `npm run tauri dev`, `npm run tauri build -- --no-bundle`.
import { run } from '@tauri-apps/cli'

process.env.TAURI_APP_PATH ??= '../app'
process.env.TAURI_FRONTEND_PATH ??= '.'
await run(process.argv.slice(2), 'tauri')
