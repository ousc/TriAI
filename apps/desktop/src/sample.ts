// Fixed presentation fixtures only. The service will supply projections and source spans.
export const versions = [
  { branch: 'main', commit: '38ac91f', dependency: 'event-bus@2.1', bus: 'cd44a8b' },
  { branch: 'release', commit: 'c41b02e', dependency: 'event-bus@2.0', bus: '8402a1e' },
] as const
export type Version = typeof versions[number]
export type Row = {
  name: string
  depth: number
  kind: string
  file: string
  line: number
  excerpt: string[]
  note: string
  event: string
  time: number
  duration: number
}
const publish: Row = {
  name: 'publish', depth: 0, kind: '入口', file: 'src/channel.rs', line: 42,
  excerpt: ['fn publish(msg: Message) {', '    send(msg);', '}'],
  note: '消息从频道进入发送流程。', event: '开始发布', time: 0, duration: 8,
}
const send: Row = {
  name: 'send', depth: 1, kind: '函数', file: 'src/sender.rs', line: 18,
  excerpt: ['fn send(msg: Message) {', '    let data = encode(msg);', '    bus::write(data);', '}'],
  note: '先编码消息，再写入事件总线。', event: '准备消息', time: 0.2, duration: 7.6,
}
const encode: Row = {
  name: 'encode', depth: 2, kind: '函数', file: 'src/codec.rs', line: 63,
  excerpt: ['fn encode(msg: Message) -> Vec<u8> {', '    msg.to_bytes()', '}'],
  note: '序列化后的字节由发送方传入事件总线。', event: '编码消息', time: 0.5, duration: 1.5,
}
const write: Row = {
  name: 'write', depth: 2, kind: '跨仓', file: 'bus/src/pipe.rs', line: 27,
  excerpt: ['fn write(data: Vec<u8>) {', '    pipe.send(EVENT, data);', '}'],
  note: '写入端使用 EVENT 通道。运行记录中的消息标识与接收端一致。', event: '写入通道', time: 2.4, duration: 5,
}
const receive: Row = {
  name: 'receive', depth: 3, kind: 'IPC', file: 'bus/src/receiver.rs', line: 81,
  excerpt: ['fn receive(data: Vec<u8>) {', '    dispatch(data);', '}'],
  note: '运行蜜记录了 EVENT 通道上同一消息的接收事件。', event: '接收消息', time: 5, duration: 6,
}
const dispatch: Row = {
  name: 'dispatch', depth: 4, kind: '函数', file: 'bus/src/router.rs', line: 36,
  excerpt: ['fn dispatch(data: Vec<u8>) {', '    listener.on_event(data);', '}'],
  note: '路由器将消息交给已注册的监听器。', event: '分发消息', time: 6, duration: 4.5,
}
const listener: Row = {
  name: 'on_event', depth: 5, kind: '回调', file: 'src/listener.rs', line: 54,
  excerpt: ['fn on_event(data: Vec<u8>) {', '    inbox.push(data);', '}'],
  note: '监听器收到回调，将消息放入收件队列。', event: '监听器回调', time: 7, duration: 3,
}
export const rows = [publish, send, encode, write, receive, dispatch, listener]
export const priorRows = [
  publish,
  { ...send, excerpt: ['fn send(msg: Message) {', '    bus::write(msg.to_bytes());', '}'], note: '发送方直接转换消息字节并写入总线。' },
  write,
  { ...receive, excerpt: ['fn receive(data: Vec<u8>) {', '    listener.on_event(data);', '}'], note: '接收端直接回调监听器。' },
  { ...listener, depth: 4 },
]
export function forVersion(version: Version) {
  return version.branch === 'main' ? rows : priorRows
}
export const matrix = [
  ['publish', 'send', 'send'],
  ['send', 'write', 'encode · write'],
  ['encode', null, 'to_bytes'],
  ['write', 'receive', 'receive'],
  ['receive', 'on_event', 'dispatch'],
  ['dispatch', null, 'on_event'],
  ['on_event', 'inbox.push', 'inbox.push'],
] as const
export function visibleRows(data: Row[], collapsed: Set<string>, query: string) {
  const term = query.trim().toLowerCase()
  if (term) return data.filter(row => [row.file, row.name, row.kind].some(value => value.toLowerCase().includes(term)))
  let hiddenBelow = Infinity
  return data.filter(row => {
    if (row.depth > hiddenBelow) return false
    hiddenBelow = collapsed.has(row.name) ? row.depth : Infinity
    return true
  })
}
