// A scope describes directories relative to the root of a pinned tree.
// Git must never interpret a user-supplied directory as a glob or option.
export function normalizeDirs(input=[]){
 if(!Array.isArray(input))throw Error('BAD_FRAME')
 const unique=new Set()
 for(const raw of input){
  if(typeof raw!=='string'||/[\\:\p{Cc}\p{Cs}]/u.test(raw))throw Error('BAD_FRAME')
  const dir=raw.trim().replace(/\/+$/,'')
  if(dir.split('/').some(p=>!p||p!==p.trim()||p==='.'||p==='..'||p.toLowerCase()==='.git'))throw Error('BAD_FRAME')
  unique.add(dir)
 }
 return [...unique].sort().filter(dir=>{
  for(let n=dir.indexOf('/');n>=0;n=dir.indexOf('/',n+1))if(unique.has(dir.slice(0,n)))return false
  return true
 })
}
export function scopedGit(git,input){
 const paths=normalizeDirs(input).map(dir=>dir+'/')
 if(!paths.length)return git
 return (repo,op,...args)=>{
  if(op==='--literal-pathspecs'&&args[0]==='diff-tree'&&args.at(-1)==='--')
   return git(repo,op,...args,...paths)
  if(op!=='ls-tree')return git(repo,op,...args)
  if(args.at(-1)!=='--')args.push('--')
  return git(repo,'--literal-pathspecs',op,...args,...paths)
 }
}
