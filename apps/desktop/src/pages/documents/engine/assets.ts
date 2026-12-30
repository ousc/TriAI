import cmake from './cmake.json?raw'
import inventory from './codehl.json?raw'
import { installAsset } from './markit.mjs'

let loaded = false
export function installGrammars() {
  if (loaded) return
  for (const [ids, scope, grammar] of JSON.parse(inventory)) {
    installAsset(ids, scope, JSON.stringify(grammar))
  }
  installAsset('cmake|CMake|CMakeLists.txt', 'source.cmake', cmake)
  loaded = true
}
