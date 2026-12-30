// Paint the reverse of the leaf locally. The frontispiece stays fixed beneath it.
function vellum(){
  const page=document.createElement('canvas')
  page.width=1440
  page.height=960
  const ink=page.getContext('2d')!
  const wash=ink.createRadialGradient(730,455,24,730,455,870)
  wash.addColorStop(0,'#e6c388')
  wash.addColorStop(.68,'#ba8749')
  wash.addColorStop(1,'#542610')
  ink.fillStyle=wash
  ink.fillRect(0,0,1440,960)
  let seed=937
  const random=()=>((seed=seed*16807%2147483647)/2147483647)
  // Mottled washes, tide marks and minute flecks use the same seed on replay.
  for(let i=0;i<730;i++){
    const x=random()*1440,y=random()*960,r=4+random()**3*115
    const stain=ink.createRadialGradient(x,y,0,x,y,r)
    stain.addColorStop(0,i%3?'#6d331313':'#ffecaa22')
    stain.addColorStop(.86,i%3?'#6d33130c':'#ffecaa12')
    stain.addColorStop(.92,i%5?'#6d331307':'#6d331324')
    stain.addColorStop(1,'#6d331300')
    ink.fillStyle=stain
    ink.fillRect(x-r,y-r,r*2,r*2)
  }
  for(let i=0;i<29000;i++){
    ink.fillStyle=i%2?'#66300518':'#ffffed2d'
    ink.fillRect(random()*1440,random()*960,random()*7,.35+random()*1.5)
  }
  ink.save()
  ink.fillStyle='#481d09'
  ink.translate(0,8)
  for(const start of [101,1030]){
    for(let line=0;line<24;line++){
      ink.save()
      ink.translate(start,112+line*31)
      ink.rotate((random()-.5)*.05)
      ink.font='italic 19px Georgia, serif'
      // Marginal notes drawn from Greek nouns for memory, stars, bees and honey.
      const notes=['μνήμη','ἄστρον','μέλισσα','μέλι','Δελφοί','χρόνος','σοφία']
      let cursor=0
      while(cursor<255){
        const word=notes[Math.floor(random()*notes.length)]
        ink.globalAlpha=.22+random()*.31
        ink.fillText(word,cursor,0)
        cursor+=ink.measureText(word).width+9+random()*15
      }
      ink.restore()
    }
  }
  ink.restore()
  ink.strokeStyle='#633718'
  for(const d of [22,28,50,54])ink.strokeRect(d,d,1440-2*d,960-2*d)
  for(const x of [40,1400])for(let y=40;y<=920;y+=22){
    ink.save()
    ink.translate(x,y)
    ink.rotate(Math.PI/4)
    ink.strokeRect(-5,-5,10,10)
    ink.restore()
  }
  ink.translate(720,480)
  ink.strokeStyle='#75411d96'
  ink.lineWidth=2
  for(const radius of [126,137,183,190,210]){
    ink.beginPath()
    ink.arc(0,0,radius,0,2*Math.PI)
    ink.stroke()
  }
  for(let i=0;i<72;i++){
    ink.rotate(Math.PI/36)
    ink.beginPath()
    ink.moveTo(190,0)
    ink.lineTo(i%6?196:218,0)
    ink.stroke()
  }
  // Calibrated outer ring and a second tilted ecliptic.
  ink.save()
  ink.rotate(-.38)
  ink.strokeStyle='#532d15a3'
  ink.lineWidth=1.1
  for(const stretch of [.34,.73,1]){
    ink.beginPath()
    ink.ellipse(0,0,281,281*stretch,0,0,Math.PI*2)
    ink.stroke()
  }
  for(let group=0;group<12;group++){
    ink.rotate(Math.PI/6)
    ink.beginPath()
    ink.moveTo(212,0)
    ink.lineTo(335,0)
    ink.stroke()
    let x=236,y=13
    for(let j=0;j<6;j++){
      const nx=224+random()*61,ny=8+17*j
      ink.beginPath()
      ink.moveTo(x,y)
      ink.lineTo(nx,ny)
      ink.stroke()
      ink.fillStyle=j===3?'#f9d78e':'#673815'
      ink.beginPath()
      ink.arc(nx,ny,j===3?4:2,0,2*Math.PI)
      ink.fill()
      x=nx
      y=ny
    }
  }
  ink.restore()
  ink.lineWidth=4
  for(const side of [-1,1]){
    ink.save()
    ink.scale(side,1)
    for(const [x,y,r,tilt] of [[55,-19,51,-.49],[48,13,40,.38]]){
      ink.beginPath()
      ink.ellipse(x,y,r,15,tilt,0,Math.PI*2)
      ink.stroke()
    }
    ink.restore()
  }
  ink.beginPath()
  ink.ellipse(0,23,21,48,0,0,Math.PI*2)
  ink.moveTo(18,-40)
  ink.arc(0,-40,18,0,Math.PI*2)
  ink.stroke()
  for(const y of [8,23,38,53]){
    ink.beginPath()
    ink.moveTo(-17,y)
    ink.quadraticCurveTo(0,y+9,17,y)
    ink.stroke()
  }
  ink.resetTransform()
  // Contrasting ridges make folds visible as the leaf curls toward the light.
  for(const [x,y,angle,length] of [[480,0,.02,990],[958,0,-.025,990],[0,470,-1.57,1450]]){
    ink.save()
    ink.translate(x,y)
    ink.rotate(angle)
    const ridge=ink.createLinearGradient(-26,0,19,0)
    ridge.addColorStop(0,'#57290700')
    ridge.addColorStop(.53,'#59280742')
    ridge.addColorStop(.58,'#ffe6ae6e')
    ridge.addColorStop(1,'#f1d49a00')
    ink.fillStyle=ridge
    for(let offset=0;offset<length;offset+=2){
      ink.save()
      ink.translate(1.9*Math.sin(offset/33)+random()*1.5,offset)
      ink.fillRect(-26,0,45,2)
      ink.restore()
    }
    ink.restore()
  }
  for(let i=0;i<1450;i++){
    ink.fillStyle=i%3?'#5a280f3b':'#fbd99c55'
    ink.beginPath()
    ink.ellipse(random()*1440,random()*960,random()**4*5+.45,random()*2+.6,random()*3,0,2*Math.PI)
    ink.fill()
  }
  // Tear the silhouette itself, leaving the scene visible through notches.
  ink.globalCompositeOperation='destination-in'
  ink.beginPath()
  for(const side of [0,1]){
    for(let i=0;i<=480;i++){
      const y=side?960-i*2:i*2
      const notch=Math.max(0,23-Math.abs(y-210-side*104)*1.9,19-Math.abs(y-624+side*83))
      const x=7+notch+random()*4+2*Math.sin(y/14)+3*Math.sin(y/43)
      ink.lineTo(side?1440-x:x,y)
    }
  }
  ink.closePath()
  ink.fillStyle='#000'
  ink.fill()
  return page
}

// Project the turning edge as a cylinder. Only the shaded reverse and the
// curled edge cover the scene, so the illustration itself never stretches.
export function turnLeaf(canvas:HTMLCanvasElement){
  const ctx=canvas.getContext('2d')
  if(!ctx)return
  const start=performance.now()
  let page:HTMLCanvasElement|undefined
  // Bake the paper between scenes, outside the short page-turn frame budget.
  window.setTimeout(()=>{
    if(canvas.isConnected&&performance.now()-start<3400)page=vellum()
  },1750)
  function draw(now:number){
    if(!canvas.isConnected||!ctx)return
    const t=(now-start-3450)/1280
    if(t>=1){canvas.width=1;return}
    requestAnimationFrame(draw)
    if(t<0)return
    if(!page)page=vellum()
    if(canvas.width!==1440){
      canvas.width=1440
      canvas.height=960
    }
    const travel=(1-Math.cos(t*Math.PI))/2
    const edge=1520-3200*travel
    const bend=Math.sin(t*Math.PI)
    const radius=110*bend
    ctx.clearRect(0,0,1440,960)
    ctx.save()
    ctx.translate(edge,0)
    ctx.transform(1,-.025*bend,-.095*bend,1,48*bend,0)
    ctx.shadowColor='#130b04c9'
    ctx.shadowBlur=54*bend
    ctx.shadowOffsetX=-16*bend
    ctx.drawImage(page,0,-48,1440,1080)
    ctx.shadowBlur=0
    ctx.shadowColor='transparent'
    // Keep the reprojected strips and shading inside the ragged sheet.
    ctx.globalCompositeOperation='source-atop'
    for(let i=0;i<48;i++){
      const a=i*Math.PI/96
      const b=(i+1)*Math.PI/96
      const x=radius*(1-Math.cos(a))
      const width=radius*(Math.cos(a)-Math.cos(b))
      const lift=42*Math.cos(a)*bend
      ctx.drawImage(page,a*radius,0,Math.max(1,(b-a)*radius),960,x,-48-lift,width+1,1080+2*lift)
    }
    const shade=ctx.createLinearGradient(0,0,Math.max(1,2.2*radius),0)
    shade.addColorStop(0,'#482005d9')
    shade.addColorStop(.12,'#fff3bc8c')
    shade.addColorStop(.45,'#79401842')
    shade.addColorStop(1,'#75451800')
    ctx.fillStyle=shade
    ctx.fillRect(0,-100,radius*2.2,1190)
    ctx.restore()
  }
  requestAnimationFrame(draw)
}
