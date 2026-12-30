// Passes packets between a computer and its phones. Both sides encrypt them for each other.
import { DurableObject } from 'cloudflare:workers'

// The most phones of one computer at the same time.
const CROWD = 16
// The most of them with the same address.
const SHARE = 8
// How long a side may wait for the other one, in milliseconds.
const PATIENCE = 15000
// A phone that has been here for longer has shown the computer who it is.
const YOUNG = 25000
// The packets that a connection may send at once, and those it gets back each second.
const BURST = 4000, PACE = 100
// The most bytes of one packet.
const PACKET = 65535
// One side has hung up, or its connection broke.
const HUNG_UP = 4000, LOST = 4001
const KEY = /^[0-9a-f]{64}$/

export default {
  async fetch(request, env) {
    const url = new URL(request.url)
    const host = url.pathname === '/host'
    const key = url.searchParams.get(host ? 'key' : 'to')
    if (!host && url.pathname !== '/link' || !KEY.test(key)) return new Response('Not found', { status: 404 })
    if (request.headers.get('Upgrade') !== 'websocket') return new Response('WebSocket only', { status: 426 })
    const origin = request.headers.get('Origin')
    if (origin && origin !== url.origin) return new Response('Another page', { status: 403 })
    // What a stranger does cannot use up what the computer has for its phones.
    const kind = url.searchParams.has('guest') ? 'guest' : url.pathname
    const limit = kind === 'guest' ? env.GUESTS : env.LIMIT
    if (!(await limit.limit({ key: kind + ' ' + source(request) })).success) return new Response('Too many', { status: 429 })
    return env.ROOMS.getByName(key).fetch(request)
  },
}

const hex = bytes => Array.from(new Uint8Array(bytes), b => b.toString(16).padStart(2, '0')).join('')
const unhex = text => Uint8Array.from(text.match(/../g), two => parseInt(two, 16))

// The address of the other side. The networks of IPv6 count as one address each.
function source(request) {
  const ip = request.headers.get('CF-Connecting-IP') || ''
  if (!ip.includes(':')) return ip
  const [left, right] = ip.split('::').map(side => side ? side.split(':') : [])
  if (right) left.push(...Array(8 - left.length - right.length).fill('0'), ...right)
  return left.slice(0, 4).map(part => part.padStart(4, '0')).join(':')
}

function same(a, b) {
  return a.byteLength === b.byteLength && crypto.subtle.timingSafeEqual(a, b)
}

export class Room extends DurableObject {
  // The first packet of each phone, until the computer has come for it.
  early = new Map()
  // What is left of the packets of each connection, and since when.
  left = new Map()

  open(tag) {
    return this.ctx.getWebSockets(tag).filter(ws => ws.readyState === WebSocket.OPEN)
  }

  computer() {
    return this.open('host').find(ws => ws.deserializeAttachment().computer)
  }

  async fetch(request) {
    const url = new URL(request.url)
    const guest = url.searchParams.get('guest')
    const { 0: far, 1: ws } = new WebSocketPair()
    this.sweep()
    if (url.pathname === '/link') {
      if (!this.computer()) return new Response('The computer is not here', { status: 503 })
      const from = source(request)
      if (!this.room(from)) return new Response('Too many', { status: 429 })
      const id = hex(crypto.getRandomValues(new Uint8Array(16)))
      this.accept(ws, ['phone', 'phone ' + id], { peer: 'leg ' + id, id, from })
    } else if (guest) {
      if (!this.open('phone ' + guest).length || this.ctx.getWebSockets('leg ' + guest).length) {
        return new Response('Gone', { status: 404 })
      }
      this.accept(ws, ['leg ' + guest], { peer: 'phone ' + guest })
      const packet = this.early.get(guest)
      this.early.delete(guest)
      if (packet) ws.send(packet)
    } else {
      const pair = await crypto.subtle.generateKey('X25519', true, ['deriveBits'])
      const challenge = await crypto.subtle.exportKey('raw', pair.publicKey)
      const proof = await this.proof(pair.privateKey, challenge, unhex(url.searchParams.get('key')))
      const strangers = this.open('host').filter(ws => ws.deserializeAttachment().proof)
      if (strangers.length >= CROWD) this.end(this.oldest(strangers), LOST)
      this.accept(ws, ['host'], { proof })
      ws.send(challenge)
    }
    return new Response(null, { status: 101, webSocket: far })
  }

  accept(ws, tags, about) {
    this.ctx.acceptWebSocket(ws, tags)
    ws.serializeAttachment({ ...about, at: Date.now() })
  }

  oldest(all) {
    return all.reduce((a, b) => a.deserializeAttachment().at <= b.deserializeAttachment().at ? a : b)
  }

  // Makes room for a phone. When there is none, one that has not shown much yet has to go, from
  // the address with the most.
  room(from) {
    const phones = this.open('phone'), of = ws => ws.deserializeAttachment()
    const by = Map.groupBy(phones, ws => of(ws).from)
    const own = by.get(from) || []
    if (phones.length < CROWD && own.length < SHARE) return true
    const most = own.length >= SHARE ? own : [...by.values()].reduce((a, b) => a.length >= b.length ? a : b)
    const young = most.filter(ws => Date.now() - of(ws).at < YOUNG)
    if (young.length) this.end(this.oldest(young), LOST)
    return young.length > 0
  }

  // Ends what has not found its other side in time.
  sweep() {
    for (const ws of [...this.open('host'), ...this.open('phone')]) {
      const { at, peer, computer } = ws.deserializeAttachment()
      if (!computer && Date.now() - at > PATIENCE && !(peer && this.open(peer).length)) this.end(ws, LOST)
    }
  }

  // What the computer with the private key of this room answers.
  async proof(own, challenge, computer) {
    const key = await crypto.subtle.importKey('raw', computer, 'X25519', false, [])
    const shared = await crypto.subtle.deriveBits({ name: 'X25519', public: key }, own, 256)
    const parts = [new TextEncoder().encode('nimbeam relay 1'), shared, challenge, computer]
    return crypto.subtle.digest('SHA-256', await new Blob(parts).arrayBuffer())
  }

  webSocketMessage(ws, packet) {
    const { peer, id, proof } = ws.deserializeAttachment()
    if (typeof packet === 'string' || packet.byteLength > PACKET) return this.end(ws, LOST)
    if (proof) {
      if (!same(proof, packet)) return this.end(ws, HUNG_UP)
      const old = this.computer()
      ws.serializeAttachment({ computer: true })
      ws.send(new ArrayBuffer(0))
      if (old) this.end(old, LOST)
      return
    }
    const [other] = peer ? this.open(peer) : []
    if (other) return this.spend(ws) ? other.send(packet) : this.end(ws, LOST)
    // A phone says one thing and waits for the answer.
    const computer = this.computer()
    if (!id || !computer || this.early.has(id)) return this.end(ws, LOST)
    this.early.set(id, packet)
    computer.send(unhex(id))
  }

  spend(ws) {
    const now = Date.now()
    const { count, at } = this.left.get(ws) || { count: BURST, at: now }
    const left = Math.min(BURST, count + (now - at) / 1000 * PACE) - 1
    this.left.set(ws, { count: left, at: now })
    return left >= 0
  }

  webSocketClose(ws, code) {
    this.end(ws, code === HUNG_UP ? HUNG_UP : LOST)
  }

  webSocketError(ws) {
    this.end(ws, LOST)
  }

  // Ends a connection and the one at its other side.
  end(ws, code) {
    const { peer, id } = ws.deserializeAttachment()
    this.early.delete(id)
    this.left.delete(ws)
    for (const side of peer ? [ws, ...this.open(peer)] : [ws]) side.close(code)
  }
}
