// Events only wake the HTTP reader. Its "from" cursor always belongs to the
// last rendered snapshot, even if a slow render spans several compilations.
export function subscribe(onRevision, onError) {
  let stopped=false, busy=false, pending=false, connected=false
  let socket, reconnect, watchdog, pollTimer
  let delay=500, diagnostic=null

  function pollLater() {
    clearTimeout(pollTimer)
    if (!stopped) pollTimer=setTimeout(wake,250)
  }

  async function wake() {
    if (stopped) return
    clearTimeout(pollTimer)
    if (busy) {
      pending=true
      return
    }
    busy=true
    let retry=false
    try {
      // A false result requests a retry (e.g. an output changed mid-fetch).
      retry=await onRevision()===false
      if (!stopped && !pending && diagnostic) onError(diagnostic)
    } catch (error) {
      retry=true
      if (!stopped) onError(error.message || String(error))
    } finally {
      busy=false
      if (pending) {
        pending=false
        wake()
      } else if (retry || !connected) pollLater()
    }
  }

  function disconnect() {
    if (socket) {
      socket.onclose=socket.onerror=socket.onmessage=null
      socket.close()
      socket=null
    }
    clearTimeout(watchdog)
    clearTimeout(reconnect)
    if (stopped) return
    if (connected) {
      connected=false
      wake()
    }
    reconnect=setTimeout(connect,delay)
    delay=Math.min(10000,delay*2)
  }

  function connect() {
    if (stopped || !window.WebSocket) return
    const url=new URL('/events',location.href)
    url.protocol=url.protocol==='https:' ? 'wss:' : 'ws:'
    try {
      socket=new WebSocket(url)
    } catch {
      disconnect()
      return
    }
    watchdog=setTimeout(disconnect,5000)
    socket.onclose=socket.onerror=disconnect
    socket.onmessage=({data})=>{
      let message
      try { message=JSON.parse(data) } catch { return disconnect() }
      if (!message || typeof message!=='object') return disconnect()
      clearTimeout(watchdog)
      watchdog=setTimeout(disconnect,40000)
      if (message.heartbeat===true) return
      if (!('version' in message || 'error' in message)) return disconnect()
      connected=true
      delay=500
      diagnostic=message.error || null
      wake()
    }
  }

  // Do not wait for a failed handshake before starting the fallback reader.
  pollLater()
  connect()
  return ()=>{
    stopped=true
    clearTimeout(pollTimer)
    disconnect()
  }
}
