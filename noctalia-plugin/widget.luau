--!nonstrict
-- Native application menu labels in the Noctalia bar.
-- Click to open; hover across top-level labels while open to switch menus.

local PANEL_ID = "majidwat/globalmenu:menu"
local snapshot = noctalia.state.get("globalmenu.snapshot")
local errorMessage = noctalia.state.get("globalmenu.error")
local selectedMenuId = noctalia.state.get("globalmenu.selectedMenuId")
local panelOpen = noctalia.state.get("globalmenu.panelOpen") == true

local function menuSnapshot()
  local response = snapshot and snapshot.menu
  if response == nil or response.result ~= "menu_snapshot" or response.data == nil then
    return nil
  end
  return response.data.snapshot or response.data
end

local function topLevelItems()
  local menu = menuSnapshot()
  local result = {}
  for _, item in ipairs(menu and menu.items or {}) do
    if type(item) == "table" and item.visible ~= false
      and item.kind ~= "separator" and item.kind ~= "section"
      and item.label ~= nil and item.label ~= "" then
      table.insert(result, item)
    end
  end
  return result
end

local function setSelected(item)
  if item == nil or item.id == nil then return end
  if selectedMenuId == item.id then return end
  selectedMenuId = item.id
  noctalia.state.set("globalmenu.selectedMenuId", item.id)
end

local function selectMenu(item)
  if item == nil or item.id == nil then return end

  local isOpen = noctalia.state.get("globalmenu.panelOpen") == true
  local current = noctalia.state.get("globalmenu.selectedMenuId")

  if isOpen and current == item.id then
    noctalia.togglePanel(PANEL_ID)
    return
  end

  setSelected(item)
  if not isOpen then
    noctalia.togglePanel(PANEL_ID)
  end
end

local function hoverMenu(item, state)
  if state == "true" and noctalia.state.get("globalmenu.panelOpen") == true then
    setSelected(item)
  end
end

local function render()
  local items = topLevelItems()
  local children = {}

  for _, item in ipairs(items) do
    local active = panelOpen and selectedMenuId == item.id
    table.insert(children, ui.row({
      key = "globalmenu-top-" .. tostring(item.id),
      align = "center",
      paddingH = 7,
      paddingV = 5,
      radius = 7,
      fill = active and "primary/0.16" or nil,
      onClick = function() selectMenu(item) end,
      onHover = function(state) hoverMenu(item, state) end,
      tooltip = item.label,
    }, {
      ui.label({
        text = item.label,
        color = active and "primary" or nil,
        fontWeight = active and "semibold" or "medium",
      }),
    }))
  end

  if #children == 0 and errorMessage ~= nil then
    table.insert(children, ui.row({ gap = 6, align = "center" }, {
      ui.glyph({ name = "alert-circle", size = 14 }),
      ui.label({ text = "Menu unavailable" }),
    }))
  end

  barWidget.setVisible(#children > 0)
  if #children > 0 then
    local container = barWidget.isVertical() and ui.column or ui.row
    barWidget.render(container({ gap = 2, align = "center" }, children))
  end

  if errorMessage then
    barWidget.setTooltip(errorMessage)
  elseif snapshot and snapshot.window and snapshot.window.title then
    barWidget.setTooltip(snapshot.window.title)
  else
    barWidget.setTooltip("Application menu")
  end
end

noctalia.state.watch("globalmenu.snapshot", function(value)
  snapshot = value
  local items = topLevelItems()
  local found = false
  for _, item in ipairs(items) do
    if item.id == selectedMenuId then found = true; break end
  end
  if not found and #items > 0 then
    selectedMenuId = items[1].id
    noctalia.state.set("globalmenu.selectedMenuId", selectedMenuId)
  end
  render()
end)

noctalia.state.watch("globalmenu.error", function(value)
  errorMessage = value
  render()
end)

noctalia.state.watch("globalmenu.selectedMenuId", function(value)
  selectedMenuId = value
  render()
end)

noctalia.state.watch("globalmenu.panelOpen", function(value)
  panelOpen = value == true
  render()
end)

render()
