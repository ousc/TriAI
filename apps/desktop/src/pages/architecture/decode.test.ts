// @vitest-environment node
import {expect,it} from 'vitest'
import {decodeKnowledge,readKnowledge} from './knowledge'

async function gzip(raw:string){
  return new Response(new Blob([raw]).stream().pipeThrough(new CompressionStream('gzip'))).blob()
}

const release='a'.repeat(40)
const file='sample/'+release+'/central.md'
const data={
  repositories:[{repo:'sample',files:['central.md'],commit:release,web:'https://gitcode.com/example/sample'}],
  release,
  links:[{source:'sample',sourceCommit:release,from:'central.md',line:1,text:'source',
    target:'sample',targetCommit:release,to:'central.md',endLine:2,targetText:'destination',
    status:'candidate',kind:'docs',resource:'example',count:1}],
  texts:{[file]:'source\ndestination\n'+('reader [{}] ", \\ 🔎 文档\n').repeat(30000)},
  schema:'triai.atlas/1',
}
it('streams the archive across escaped delimiters and multibyte characters without dropping text',async()=>{
  const archive=await gzip(JSON.stringify(data,null,2))
  expect(await decodeKnowledge(archive)).toEqual(readKnowledge(data))
})

it('rejects truncated containers, invalid separators, trailing data and mismatched quotes',async()=>{
  const raw=JSON.stringify({...data,texts:{[file]:'source\ndestination'}})
  for(const invalid of [
    raw.slice(0,-1),raw+'{}',raw.replace('],"release"',']"release"'),raw.replace('],"release"',',],"release"'),
    raw.replace('"line":1','"line":2'),raw.replace('"source"','"bad"'),
  ]){
    await expect(decodeKnowledge(await gzip(invalid))).rejects.toThrow()
  }
})
