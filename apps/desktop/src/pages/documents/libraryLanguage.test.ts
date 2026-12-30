import {expect, test} from 'vitest'
import {hasEnglish, parse} from './library'

function read(lines: string[], language:'zh'|'en',name='guide.md') {
  const doc=parse({md:lines.join('\r\n'),name,digest:'unchanged'},language)
  expect(doc.lines).toEqual(lines)
  expect(doc.md).toBe(lines.join('\r\n'))
  expect(doc.digest).toBe('unchanged')
  return {parts:doc.parts,body:doc.parts.map(p=>p.body).join('')}
}

test('handles bilingual Markdown outside numbered chapters without moving source headings',()=>{
  const lines=['# 标题:en{Title}:','中文第一行','中文第二行','',':::en','English paragraph.',':::','','## 说明:en{Notes}:','共有']
  expect(hasEnglish(lines.join('\n'))).toBe(true)
  const zh=read(lines,'zh'),en=read(lines,'en')
  expect(zh.body).toContain('中文第一行\n中文第二行')
  expect(zh.body).not.toContain('English')
  expect(en.body).toContain('English paragraph.')
  expect(en.body).not.toContain('中文')
  expect(en.body).toContain('共有')
  expect(en.parts.map(p=>p.title)).toEqual(['Title','Notes'])
  expect(zh.parts.map(p=>p.id)).toEqual(['guide.md#L1','guide.md#L9'])
  expect(en.parts.map(p=>p.id)).toEqual(zh.parts.map(p=>p.id))
})

test('projects quoted paragraphs, nested lists and table cells independently',()=>{
  const lines=['# 类型:en{Types}:','- 第一项',':::en','- First',':::','  - 子项','  :::en','  - Child','  :::',
    '> 注释','','> :::en','> Note','> :::','','| :zh{类型}: :en{Type}: | Int8 |']
  const {body}=read(lines,'en','docs/Chapter_02_Types.md')
  expect(body).toContain('- First\n  - Child')
  expect(body).toContain('> Note')
  expect(body).toContain('Type | Int8')
  expect(body).not.toMatch(/[\u4e00-\u9fff]|:::|:en\{/)
})

test('keeps shared code, counts empty lines and supports closed and half-open MarkIt ranges',()=>{
  const lines=[':::en','Example',':::','~~~cj [2,4..=5:zh,6..9:en]','shared','中','','中','中','English','English','English','shared','~~~']
  expect(read(lines,'zh').body).toContain('~~~cj\nshared\n中\n\n中\n中\nshared\n~~~')
  expect(read(lines,'en').body).toContain('~~~cj\nshared\n\nEnglish\nEnglish\nEnglish\nshared\n~~~')
})

test('literal directives inside code and unclosed translations are never hidden',()=>{
  const lines=['~~~markdown',':::en','example',':::','~~~',':::en','unfinished']
  expect(hasEnglish(lines.join('\n'))).toBe(false)
  expect(read(lines,'zh').body).toEqual(lines.join('\n')+'\n')
})

test('projects inline translations in standalone indexes and retains relative link targets',()=>{
  const lines=['# 目录:en{Contents}:', '', '- [名称:en{Names}:](../../guide/names.md) 和 [值:en{Values}:](../values.md#examples)',
    '- [`Thing` 属性:en{`Thing` properties}:](properties.md)', '`:en{literal}:`']
  expect(hasEnglish(lines.join('\n'))).toBe(true)
  expect(read(lines,'zh').body).toContain('- [名称](../../guide/names.md) 和 [值](../values.md#examples)')
  const english=read(lines,'en').body
  expect(english).toContain('# Contents')
  expect(english).toContain('- [Names](../../guide/names.md) 和 [Values](../values.md#examples)')
  expect(english).toContain('[`Thing` properties](properties.md)')
  expect(english).toContain('`:en{literal}:`')
  expect(hasEnglish('`:en{literal}:`\n~~~\n:en{example}:\n~~~')).toBe(false)
})
