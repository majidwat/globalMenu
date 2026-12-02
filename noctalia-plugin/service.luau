--!nonstrict
-- Event-driven Noctalia bridge. The Rust CLI owns the Unix socket protocol;
-- this service reacts to compositor focus changes and publishes native snapshots.

local subscription = nil
local refreshPending = false
local refreshAgain = false
local eventStreamStarted = false
local refresh

local function publishError(message)
  noctalia.state.set("globalmenu.error", message)
end

local function stopSubscription()
  if subscription ~= nil then
    noctalia.compositor.unsubscribe(subscription)
    subscription = nil
  end
end

local function subscribe()
  if subscription ~= nil or noctalia.compositor.name() ~= "hyprland" then
    return
  end
  subscription = noctalia.compositor.subscribe(
    { events = { "activewindowv2", "activewindow", "closewindow" } },
    function(event, _data)
      if event == "activewindowv2" or event == "activewindow" or event == "closewindow" then
        refresh()
      end
    end
  )
end

local function finishRefresh()
  refreshPending = false
  if refreshAgain then
    refreshAgain = false
    refresh()
  end
end

refresh = function()
  if refreshPending then
    refreshAgain = true
    return
  end
  refreshPending = true
  local accepted = noctalia.runAsync({ "globalmenuctl", "snapshot" }, function(result)
    if result.exitCode ~= 0 then
      publishError(result.stderr ~= "" and result.stderr or "Global Menu daemon is unavailable.")
      finishRefresh()
      return
    end
    if result.stdoutTruncated then
      publishError("Global Menu response was truncated.")
      finishRefresh()
      return
    end
    local snapshot, decodeError = noctalia.json.decode(result.stdout)
    if snapshot == nil then
      publishError(decodeError or "Could not decode Global Menu response.")
      finishRefresh()
      return
    end
    noctalia.state.set("globalmenu.snapshot", snapshot)
    noctalia.state.set("globalmenu.error", nil)
    finishRefresh()
  end, 6000)
  if not accepted then
    publishError("Could not start globalmenuctl. Check that it is installed and in PATH.")
    finishRefresh()
  end
end

local function handleDaemonEvent(event)
  if event == nil or event.event == nil then
    return
  end
  if event.event == "focus_changed"
    or event.event == "menu_updated"
    or event.event == "provider_status"
    or event.event == "window_closed"
  then
    refresh()
  elseif event.event == "menu_activation_requested" then
    noctalia.state.set("globalmenu.activationRequest", event.data)
    if noctalia.state.get("globalmenu.panelOpen") == true then
      refresh()
    else
      noctalia.togglePanel("majidwat/globalmenu:menu")
    end
  end
end

local function startEventStream()
  if eventStreamStarted then
    return
  end
  local accepted = noctalia.runStream(
    "while true; do globalmenuctl events; sleep 1; done",
    function(line)
      local event, decodeError = noctalia.json.decode(line)
      if event == nil then
        publishError(decodeError or "Could not decode Global Menu event.")
      else
        handleDaemonEvent(event)
      end
    end
  )
  if accepted then
    eventStreamStarted = true
  end
end

local function start()
  noctalia.setUpdateInterval(1500)
  subscribe()
  refresh()
  startEventStream()
end

-- Top-level initialization runs for already-enabled plugins at normal startup;
-- onEnable alone is not called for that case.
start()

function onEnable()
  start()
end

function update()
  if not eventStreamStarted then
    startEventStream()
  end
end

function onSuspend()
  stopSubscription()
end

function onResume()
  noctalia.setUpdateInterval(1500)
  stopSubscription()
  subscribe()
  refresh()
  startEventStream()
end

function onIpc(event, _payload)
  if event == "refresh" then
    refresh()
  end
end

function onExit(_signal, _reason)
  eventStreamStarted = false
  stopSubscription()
end
