export function image(bytes){
 const sig=bytes.subarray(0,12).toString('hex')
 if(sig.startsWith('89504e470d0a1a0a'))return 'png'
 if(sig.startsWith('ffd8ff'))return 'jpeg'
 if(/^47494638(37|39)61/.test(sig))return 'gif'
 if(/^52494646.{8}57454250/.test(sig))return 'webp'
 if(sig.startsWith('424d'))return 'bmp'
 if(sig.startsWith('00000100'))return 'x-icon'
 if(/^.{8}66747970617669(66|73)/.test(sig))return 'avif'
 if(/^\s*(?:<\?xml[^>]*>\s*)?(?:<!--[\s\S]*?-->\s*)*<svg[\s>]/i.test(bytes.subarray(0,4096).toString()))return 'svg+xml'
}
