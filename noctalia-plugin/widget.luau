--!nonstrict
local label = "Global Menu"
local tooltip = "Open the active application's native menu"
local render

local function responseError(response)
  if response and response.result == "error" and response.data then
    return response.data.message or response.data.code or "Global Menu request failed."
  end
  return nil
end

local function updateFromSnapshot(snapshot)
  local windowResponse = snapshot and snapshot.window
  local window = windowResponse
    and windowResponse.result == "focused_window"
    and windowResponse.data
    and windowResponse.data.window
    or nil

  local daemonError = responseError(windowResponse) or responseError(snapshot and snapshot.menu)
  if daemonError then
    label = "Global Menu"
    tooltip = daemonError
  elseif window then
    local app = window.application or {}
    label = app.value or window.title or "Global Menu"
    tooltip = window.title or "Open the active application's native menu"
  else
    label = "Global Menu"
    tooltip = "No focused application window"
  end
  render()
end

render = function()
  barWidget.setGlyph("menu")
  barWidget.setText(label)
  barWidget.setTooltip(tooltip)
end

noctalia.state.watch("globalmenu.snapshot", updateFromSnapshot)

noctalia.state.watch("globalmenu.error", function(message)
  if message ~= nil and message ~= "" then
    label = "Global Menu"
    tooltip = message
  else
    updateFromSnapshot(noctalia.state.get("globalmenu.snapshot"))
    return
  end
  render()
end)

function update()
  noctalia.setUpdateInterval(1500)
  render()
end

function onClick()
  noctalia.togglePanel("majidwat/globalmenu:menu")
end
