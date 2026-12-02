--!nonstrict
local label = "Global Menu"
local tooltip = "Open the active application's native menu"

local function render()
  barWidget.setGlyph("menu")
  barWidget.setText(label)
  barWidget.setTooltip(tooltip)
end

noctalia.state.watch("globalmenu.snapshot", function(snapshot)
  local window = snapshot and snapshot.window
  if window and window.application then
    label = window.application.name or window.application.app_id or window.application.value or "Global Menu"
    tooltip = window.title or "Open the active application's native menu"
  else
    label = "Global Menu"
    tooltip = "No focused application window"
  end
  render()
end)

noctalia.state.watch("globalmenu.error", function(message)
  if message ~= nil and message ~= "" then
    tooltip = message
    render()
  end
end)

function update()
  noctalia.setUpdateInterval(1500)
  render()
end

function onClick()
  noctalia.togglePanel("majidwat/globalmenu:menu")
  noctalia.runAsync({ "globalmenuctl", "snapshot" }, function(result)
    if result.exitCode == 0 then
      local snapshot = noctalia.json.decode(result.stdout)
      if snapshot ~= nil then
        noctalia.state.set("globalmenu.snapshot", snapshot)
      end
    end
  end, 4000)
end
