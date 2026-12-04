--!nonstrict
-- Event-driven Noctalia bridge. The daemon owns compositor/provider events;
-- this service consumes the IPC stream and publishes native snapshots.

local refreshPending = false
local refreshAgain = false
local eventStreamStarted = false
local CLI = noctalia.expandPath("~/.local/bin/globalmenuctl")
local refresh

local function publishError(message)
  noctalia.state.set("globalmenu.error", message)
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
  local accepted = noctalia.runAsync({ CLI, "snapshot" }, function(result)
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
    local windowResponse = snapshot.window
    local menuResponse = snapshot.menu
    if windowResponse ~= nil and windowResponse.result == "error" and windowResponse.data ~= nil then
      publishError(windowResponse.data.message or "Could not read the focused application.")
    elseif menuResponse ~= nil and menuResponse.result == "error" and menuResponse.data ~= nil then
      publishError(menuResponse.data.message or "The focused application has no accessible native menu.")
    else
      noctalia.state.set("globalmenu.error", nil)
    end
    finishRefresh()
  end)
  if not accepted then
    publishError("Could not start globalmenuctl. Check that it is installed and in PATH.")
    finishRefresh()
  end
end

local function handleDaemonEvent(event)
  if event == nil or event.event == nil then
    return
  end

  if event.event == "focus_changed" then
    refresh()
  elseif event.event == "menu_updated" then
    -- GetMenu itself publishes menu_updated. Consume the event directly instead
    -- of requesting another snapshot (which would create an infinite refresh loop).
    local data = event.data
    local current = noctalia.state.get("globalmenu.snapshot")
    if data ~= nil and current ~= nil and current.window_id == data.window_id then
      current.menu = {
        result = "menu_snapshot",
        data = { snapshot = data.snapshot },
      }
      noctalia.state.set("globalmenu.snapshot", current)
      noctalia.state.set("globalmenu.error", nil)
    end
  elseif event.event == "window_closed" then
    local current = noctalia.state.get("globalmenu.snapshot")
    if current ~= nil and current.window_id == event.data.window_id then
      refresh()
    end
  elseif event.event == "menu_activation_requested" then
    noctalia.state.set("globalmenu.activationRequest", event.data)
  end
end
local function startEventStream()
  if eventStreamStarted then
    return
  end
  local accepted = noctalia.runStream(
    'while true; do "' .. CLI .. '" events; sleep 1; done',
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

function onResume()
  noctalia.setUpdateInterval(1500)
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
end
