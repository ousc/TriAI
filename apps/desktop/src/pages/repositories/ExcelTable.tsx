"use client";

import React, { useState, useRef, useEffect } from "react";
import { cn } from "@/lib/utils";
import {defaultRangeExtractor,useVirtualizer} from '@tanstack/react-virtual'
import {ScrollArea} from 'radix-ui'
import {Button as B} from '@/preview/ui/button'
import {Input} from '@/preview/ui/input'
import {Plus,Trash2} from 'lucide-react'


import './add-repositories.css'
interface ExcelTableProps {
  data: string[][]
  headers: string[]
  errors: string[]
  warn: (text:string)=>void
  onData: (values:string[][])=>void
  jump?: {row:number}
  fixedRows?:number
}

interface SelectionRange {
  startRow: number;
  startCol: number;
  endRow: number;
  endCol: number;
}

export const ExcelTable: React.FC<ExcelTableProps> = ({
  data,
  headers,
  onData,warn,errors,jump,fixedRows=0,
}) => {
  const [selectedCells, setSelectedCells] = useState<Set<string>>(new Set());
  const [selectionRange, setSelectionRange] = useState<SelectionRange | null>(null);
  const [editingCell, setEditingCell] = useState<{ row: number; col: number } | null>(null);
  const [editValue, setEditValue] = useState("");
  const [draggedCell, setDraggedCell] = useState<{ row: number; col: number } | null>(null);
  const [isSelecting, setIsSelecting] = useState(false);
  const tableRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  const getCellKey = (row: number, col: number) => `${row}-${col}`;

  const handleCellDoubleClick = (row: number, col: number, e: React.MouseEvent) => {
    e.stopPropagation();
    e.preventDefault();

    if(row<fixedRows&&!col)return
    // Stop any ongoing drag selection
    setIsSelecting(false);
    setDraggedCell(null);

    setEditingCell({ row, col });
    setEditValue(data[row]?.[col] || "");
  };

  const handleRowHeaderClick = (rowIndex: number, e: React.MouseEvent) => {
    e.stopPropagation();
    const newRange: SelectionRange = {
      startRow: rowIndex,
      startCol: 0,
      endRow: rowIndex,
      endCol: (data[0]?.length || 1) - 1,
    };
    setSelectionRange(newRange);
    updateSelectedCells(newRange);
  };

  const handleColHeaderClick = (colIndex: number, e: React.MouseEvent) => {
    e.stopPropagation();
    const newRange: SelectionRange = {
      startRow: 0,
      startCol: colIndex,
      endRow: data.length - 1,
      endCol: colIndex,
    };
    setSelectionRange(newRange);
    updateSelectedCells(newRange);
  };

  const handleTableHeaderClick = (e: React.SyntheticEvent) => {
    e.stopPropagation();
    const newRange: SelectionRange = {
      startRow: 0,
      startCol: 0,
      endRow: data.length - 1,
      endCol: (data[0]?.length || 1) - 1,
    };
    setSelectionRange(newRange);
    updateSelectedCells(newRange);
  };

  const updateSelectedCells = (range: SelectionRange) => {
    const cells = new Set<string>();
    const minRow = Math.min(range.startRow, range.endRow);
    const maxRow = Math.max(range.startRow, range.endRow);
    const minCol = Math.min(range.startCol, range.endCol);
    const maxCol = Math.max(range.startCol, range.endCol);

    for (let r = minRow; r <= maxRow; r++) {
      for (let c = minCol; c <= maxCol; c++) {
        cells.add(getCellKey(r, c));
      }
    }
    setSelectedCells(cells);
  };

  const handleMouseDown = (row: number, col: number, e: React.MouseEvent) => {
    tableRef.current?.focus({preventScroll:true})
    if(e.shiftKey){e.preventDefault();move(row,col,true);return}
    e.preventDefault(); // Prevent text selection
    e.stopPropagation(); // Prevent event bubbling
    setIsSelecting(true);
    setDraggedCell({ row, col });

    const newRange = { startRow: row, startCol: col, endRow: row, endCol: col };
    setSelectionRange(newRange);
    updateSelectedCells(newRange);
  };

  const handleMouseEnter = (row: number, col: number) => {
    if (isSelecting && draggedCell) {
      const newRange: SelectionRange = {
        startRow: draggedCell.row,
        startCol: draggedCell.col,
        endRow: row,
        endCol: col,
      };
      setSelectionRange(newRange);
      updateSelectedCells(newRange);
    }
  };

  const handleMouseUp = () => {
    setIsSelecting(false);
    setDraggedCell(null);
  };

  const handleEditSubmit = () => {
    if (editingCell) {
      const next=data.map(line=>line.slice())
      next[editingCell.row][editingCell.col]=editValue
      onData(next)
    }
    setEditingCell(null);
    setEditValue("");
  };
  const regain=useRef(false)
  React.useLayoutEffect(()=>{if(!editingCell&&regain.current){regain.current=false;tableRef.current?.focus({preventScroll:true})}},[editingCell])
  const scroller=useRef<HTMLDivElement>(null)
  const grid=useVirtualizer({count:data.length,getScrollElement:()=>scroller.current,estimateSize:()=>34,overscan:6,scrollPaddingStart:36,scrollPaddingEnd:36,
    rangeExtractor:range=>{
      const indices=defaultRangeExtractor(range)
      if(editingCell&&!indices.includes(editingCell.row))indices.push(editingCell.row)
      return indices.sort((a,b)=>a-b)
    }})
  const visible=grid.getVirtualItems().filter(item=>item.index<data.length)
  const active=selectionRange??{startRow:0,startCol:0,endRow:0,endCol:0}
  const r=active.endRow,c=active.endCol
  function move(i:number,j:number,extend=false){
    if(i===data.length)onData([...data,['','']])
    const next={startRow:extend?active.startRow:i,startCol:extend?active.startCol:j,endRow:i,endCol:j}
    setSelectionRange(next);updateSelectedCells(next)
    requestAnimationFrame(()=>{grid.scrollToIndex(i,{align:'auto'});if(!inputRef.current)tableRef.current?.focus({preventScroll:true})})
  }
  useEffect(()=>{move(0,0);window.addEventListener('mouseup',handleMouseUp);return()=>window.removeEventListener('mouseup',handleMouseUp)},[])
  useEffect(()=>{if(jump)move(jump.row,0)},[jump])
  const handleEditKeyDown=(e:React.KeyboardEvent<HTMLInputElement>)=>{
    if(e.nativeEvent.isComposing)return
    if(!['Tab','Enter','Escape'].includes(e.key))return
    e.preventDefault();e.stopPropagation()
    regain.current=true
    if(e.key==='Escape'){setEditingCell(null);move(r,c);return}
    const nr=e.key==='Enter'?r+1:r+c,nc=e.key==='Enter'?c:1-c
    const next=data.map(x=>x.slice());next[r][c]=editValue
    if(nr===data.length)next.push(['',''])
    onData(next);setEditingCell(null)
    const selection={startRow:nr,startCol:nc,endRow:nr,endCol:nc}
    setSelectionRange(selection);updateSelectedCells(selection)
    requestAnimationFrame(()=>grid.scrollToIndex(nr,{align:'auto'}))
  }
  function key(e:React.KeyboardEvent){
    if(e.target!==tableRef.current)return
    if(editingCell||e.nativeEvent.isComposing)return
    if(e.metaKey||e.ctrlKey){if(e.key==='a'){e.preventDefault();handleTableHeaderClick(e)}return}
    const arrows:Record<string,number[]>={ArrowUp:[-1,0],ArrowDown:[1,0],ArrowLeft:[0,-1],ArrowRight:[0,1]}
    if(arrows[e.key]){e.preventDefault();let [y,x]=arrows[e.key];move(Math.min(data.length,Math.max(0,r+y)),Math.min(1,Math.max(0,c+x)),e.shiftKey)}
    else if(e.key==='Tab'&&!e.shiftKey&&(r<data.length-1||c===0)){e.preventDefault();move(r+c,1-c)}
    else if(e.key==='Delete'||e.key==='Backspace'){e.preventDefault();onData(data.map((a,i)=>a.map((v,j)=>isCellSelected(i,j)&&(i>=fixedRows||j>0)?'':v)))}
    else if(e.key==='Enter'||e.key==='F2'||e.key.length===1){e.preventDefault();if(r<fixedRows&&!c)return;setEditingCell({row:r,col:c});setEditValue(e.key.length===1?e.key:data[r][c])}
  }
  function paste(e:React.ClipboardEvent){
    const raw=e.clipboardData.getData('text/plain')
    if(editingCell&&!/[\r\n\t]/.test(raw))return
    e.preventDefault();e.stopPropagation()
    const block=raw.replace(/\r\n?/g,'\n').replace(/\n+$/,'').split('\n').map(x=>x.split('\t'))
    const col=Math.min(c,active.startCol),start=Math.min(r,active.startRow)
    if(!col&&start<fixedRows)return warn('已选择的目录不可替换')
    if(block.some(a=>a.length+col>2))return warn('列数超出范围')
    const next=data.map(x=>x.slice())
    if(block.some((line,i)=>i+start>Math.max(active.startRow,r)&&line.some((_,j)=>next[i+start]?.[col+j])))
      return warn('下方已有内容，请先选择要替换的单元格')
    block.forEach((a,i)=>{const line=next[i+start]??=['',''];a.forEach((v,j)=>line[col+j]=v.trim())})
    setEditingCell(null);onData(next);move(start,col)
  }
  function copy(e:React.ClipboardEvent){
    if(editingCell)return
    e.preventDefault()
    const lines=data.slice(Math.min(active.startRow,r),Math.max(active.startRow,r)+1).map(a=>a.slice(Math.min(c,active.startCol),Math.max(c,active.startCol)+1).join('\t'))
    e.clipboardData.setData('text/plain',lines.join('\n'))
  }
  const isCellSelected = (row: number, col: number) => {
    return selectedCells.has(getCellKey(row, col));
  };

  const isRowSelected = (row: number) => {
    for (let col = 0; col < (data[0]?.length || 0); col++) {
      if (!selectedCells.has(getCellKey(row, col))) return false;
    }
    return selectedCells.size > 0;
  };

  const isColSelected = (col: number) => {
    for (let row = 0; row < data.length; row++) {
      if (!selectedCells.has(getCellKey(row, col))) return false;
    }
    return selectedCells.size > 0;
  };

  return (
<div className="repository-sheet sheet" ref={tableRef} tabIndex={0} onKeyDown={key} onPaste={paste} onCopy={copy} onMouseDownCapture={e=>{if(e.target instanceof Element && (e.target.tagName==='TH'||e.target.closest('td:first-child')))tableRef.current?.focus({preventScroll:true})}}>
 <div className="strip"><code>{String.fromCharCode(65+c)}{r+1}</code><span className="truncate">{editingCell?editValue:data[r]?.[c]}</span><div className="grow"/><B size="icon" variant="ghost" type="button" disabled={r+1<fixedRows} aria-label="插入行" onClick={()=>{const a=data.slice();a.splice(r+1,0,['','']);onData(a);move(r+1,0)}}><Plus/></B><B size="icon" variant="ghost" type="button" disabled={Math.min(active.startRow,r)<fixedRows} aria-label="删除选中行" onClick={()=>{onData(data.filter((_,i)=>i<Math.min(active.startRow,r)||i>Math.max(active.startRow,r)));move(0,0)}}><Trash2/></B></div>
 <ScrollArea.Root type="always" className="sheet-rail"><ScrollArea.Viewport ref={scroller} className="sheetScroll"><table aria-rowcount={data.length+1} aria-label="仓库清单"><colgroup><col width="44"/><col/><col width="28%"/></colgroup>
            <thead>
              <tr className="bg-muted">
                <th
                  onClick={handleTableHeaderClick}
                  className="w-12 h-8 border border-border bg-muted/50 text-xs font-medium text-muted-foreground cursor-pointer hover:bg-muted/70"
                >
                  #
                </th>
                {headers?.map((header, colIndex) => (
                  <th
                    key={colIndex}
                    onClick={(e) => handleColHeaderClick(colIndex, e)}
                    className={cn(
                      "min-w-24 h-8 border border-border px-2 text-xs font-medium text-muted-foreground text-left cursor-pointer hover:bg-muted/70",
                      isColSelected(colIndex) && "border-t-2 border-b-2 border-primary"
                    )}
                  >
                    {header}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
{visible.map(({index:rowIndex,start},position)=>{
  const row=data[rowIndex]
  const gap=start-(visible[position-1]?.end??0)
  return <React.Fragment key={rowIndex}>
  {gap>0&&<tr aria-hidden="true" style={{height:gap}}/>}
  <tr title={errors[rowIndex]||undefined} className={errors[rowIndex]?'badRow':''}>
                  <td
                    onClick={(e) => handleRowHeaderClick(rowIndex, e)}
                    className="w-12 h-8 border border-border bg-muted/50 text-xs font-medium text-muted-foreground text-center cursor-pointer hover:bg-muted/70"
                  >
                    {rowIndex + 1}
                  </td>
                  {row.map((cell, colIndex) => (
                    <td
                      key={colIndex}
                      className={cn(
                        "min-w-24 h-8 border border-border px-2 text-sm relative cursor-pointer",
                        "hover:bg-muted/50 transition-colors",
                        isCellSelected(rowIndex, colIndex) && "border-2 border-primary",
                        editingCell?.row === rowIndex && editingCell?.col === colIndex && "p-0"
                      )}
                      data-cell={getCellKey(rowIndex,colIndex)} aria-selected={isCellSelected(rowIndex,colIndex)}
                      onDoubleClick={(e) => handleCellDoubleClick(rowIndex, colIndex, e)}
                      onMouseDown={(e) => handleMouseDown(rowIndex, colIndex, e)}
                      onMouseEnter={() => handleMouseEnter(rowIndex, colIndex)}
                      onMouseUp={handleMouseUp}
                    >
                      {editingCell?.row === rowIndex && editingCell?.col === colIndex ? (
                        <Input
                          ref={inputRef}
                          type="text"
                          value={editValue}
                          onChange={(e) => setEditValue(e.target.value)}
                          onBlur={handleEditSubmit}
                          onKeyDown={handleEditKeyDown}
                          onMouseDown={(e) => e.stopPropagation()}
                          aria-label={headers[colIndex]+" "+(rowIndex+1)} spellCheck={false} autoComplete="off" className="w-full h-full px-2 text-sm bg-background border-0 outline-none focus:ring-0 focus:outline-none"
                          autoFocus
                        />
                      ) : (
                        <span className="truncate block">{cell}</span>
                      )}
                    </td>
                  ))}
</tr></React.Fragment>})}
<tr aria-hidden="true" style={{height:grid.getTotalSize()-(visible.at(-1)?.end??0)}}/>
            </tbody>
          </table>
        </ScrollArea.Viewport><ScrollArea.Scrollbar className="sheet-track" orientation="vertical"><ScrollArea.Thumb className="sheet-thumb"/></ScrollArea.Scrollbar></ScrollArea.Root>
</div>)}
