--!nonstrict
-- Event-driven Noctalia bridge. The Rust CLI owns the Unix socket protocol;
-- this service only reacts to compositor focus changes and publishes snapshots.

local subscription = nil
local refreshPending = false
local refreshAgain = false

local function publishError(message)
  noctalia.state.set("globalmenu.error", message)
end

local function refresh()
  if refreshPending then
    refreshAgain = true
    return
  end
  refreshPending = true
  local accepted = noctalia.runAsync({ "globalmenuctl", "snapshot" }, function(result)
    refreshPending = false
    if result.exitCode ~= 0 then
      publishError(result.stderr ~= "" and result.stderr or "Global Menu daemon is unavailable.")
      return
    end
    if result.stdoutTruncated then
      publishError("Global Menu response was truncated.")
      return
    end
    local snapshot, decodeError = noctalia.json.decode(result.stdout)
    if snapshot == nil then
      publishError(decodeError or "Could not decode Global Menu response.")
      return
    end
    noctalia.state.set("globalmenu.snapshot", snapshot)
    noctalia.state.set("globalmenu.error", nil)
    if refreshAgain then
      refreshAgain = false
      refresh()
    end
  end, 4000)
  if not accepted then
    refreshPending = false
    publishError("Could not start globalmenuctl. Check that it is installed and in PATH.")
    if refreshAgain then
      refreshAgain = false
      refresh()
    end
  end
end

function onEnable()
  refresh()
  if noctalia.compositor.name() == "hyprland" then
    subscription = noctalia.compositor.subscribe(
      { events = { "activewindowv2", "activewindow", "closewindow" } },
      function(event, _data)
        if event == "activewindowv2" or event == "activewindow" or event == "closewindow" then
          refresh()
        end
      end
    )
  end
end

function onResume()
  refresh()
end

function onIpc(event, _payload)
  if event == "refresh" then
    refresh()
  end
end

function onExit(_signal, _reason)
  if subscription ~= nil then
    noctalia.compositor.unsubscribe(subscription)
    subscription = nil
  end
end
