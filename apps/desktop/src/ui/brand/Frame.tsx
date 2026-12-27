import artwork from '../../../../../assets/triai.svg?raw'

// Keep the large engraving isolated as an image. A parent cannot pause CSS in
// an <img>, so the moving parts are drawn in the foreground by BrandArt.
let background: string | undefined
export function Frame() {
  if (!background) {
    const still = artwork.replace(/<style>[\s\S]*?<\/style>/,
      '<style>.wheel,.thread,.dust,.pulse,.flicker{display:none}</style>')
      .replace(/\sstyle="animation-[^"]*"/g, '')
    background = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(still)
  }
  return <img className="tri-scene-frame" src={background} alt="" width="1672" height="941" draggable={false}/>
}
