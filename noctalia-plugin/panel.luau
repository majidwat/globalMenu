--!nonstrict
-- Attached dropdown for the focused application's real native menu tree.

local snapshot = nil
local selectedMenuId = nil
local windowId = nil
local navigation = {}
local pending = false
local CLI = noctalia.expandPath("~/.local/bin/globalmenuctl")

local ROW_HEIGHT = 34

local function getMenuSnapshot()
  local response = snapshot and snapshot.menu
  if response == nil or response.result ~= "menu_snapshot" or response.data == nil then
    return nil
  end
  return response.data.snapshot or response.data
end

local function findItem(items, wantedId)
  for _, item in ipairs(items or {}) do
    if item.id == wantedId then return item end
    local found = findItem(item.children, wantedId)
    if found ~= nil then return found end
  end
  return nil
end

local function selectedRoot()
  local menu = getMenuSnapshot()
  if menu == nil then return nil end
  return findItem(menu.items, selectedMenuId)
end

local function visibleItems(items)
  local result = {}
  for _, item in ipairs(items or {}) do
    if type(item) == "table" and item.visible ~= false then
      if item.kind == "section" then
        for _, child in ipairs(visibleItems(item.children)) do
          table.insert(result, child)
        end
      else
        table.insert(result, item)
      end
    end
  end
  return result
end

local function currentItems()
  local root = selectedRoot()
  if root == nil then return {} end
  local items = root.children or {}
  for _, itemId in ipairs(navigation) do
    local parent = findItem(items, itemId)
    if parent == nil then return {} end
    items = parent.children or {}
  end
  return visibleItems(items)
end

local function activate(item)
  if pending or item == nil or item.id == nil or item.enabled == false then return end
  pending = true
  render()
  local accepted = noctalia.runAsync({ CLI, "activate", tostring(windowId), tostring(item.id) }, function(result)
    pending = false
    if result.exitCode == 0 then
      panel.close()
    else
      render()
    end
  end)
  if not accepted then
    pending = false
    render()
  end
end

local function enterSubmenu(item)
  if pending or item == nil then return end
  if item.children ~= nil and #item.children > 0 then
    table.insert(navigation, item.id)
    render()
  elseif item.kind ~= "separator" then
    -- Provider kinds may be "unknown" for accessible menu items; the daemon
    -- still owns activation by stable item ID, so every enabled leaf is actionable.
    activate(item)
  end
end

local function goBack()
  if pending or #navigation == 0 then return end
  table.remove(navigation)
  render()
end

local function itemLabel(item)
  local label = item.label or ""
  if item.toggle and item.toggle.check then
    label = (item.toggle.check.checked and "✓  " or "    ") .. label
  elseif item.toggle and item.toggle.radio then
    label = (item.toggle.radio.checked and "●  " or "○  ") .. label
  end
  return label
end

local function renderItem(item, index)
  if item.kind == "separator" then
    return ui.separator({ thickness = 1, spacing = 4, color = "on_surface/0.12" })
  end

  local hasChildren = item.children ~= nil and #item.children > 0
  local label = itemLabel(item)
  local accelerator = item.accelerator
  local row = {
    ui.label({
      text = label,
      color = item.enabled == false and "on_surface/0.4" or "on_surface",
      maxLines = 1,
      maxWidth = 230,
    }),
  }

  if accelerator ~= nil and accelerator ~= "" then
    table.insert(row, ui.box({ flexGrow = 1 }))
    table.insert(row, ui.label({ text = accelerator, color = "on_surface/0.45", fontSize = 11 }))
  end
  if hasChildren then
    if accelerator == nil or accelerator == "" then
      table.insert(row, ui.box({ flexGrow = 1 }))
    end
    table.insert(row, ui.glyph({ name = "chevron-right", size = 13, color = "on_surface/0.55" }))
  end

  return ui.row({
    key = "globalmenu-item-" .. tostring(#navigation) .. "-" .. tostring(item.id or index),
    height = ROW_HEIGHT,
    gap = 10,
    align = "center",
    paddingH = 10,
    radius = 6,
    fill = "on_surface/0.04",
    onClick = function() enterSubmenu(item) end,
  }, row)
end

function render()
  local root = selectedRoot()
  local items = currentItems()
  local title = root and root.label or "Application Menu"
  local children = {}

  if #navigation > 0 then
    local parent = root
    for _, itemId in ipairs(navigation) do
      parent = findItem(parent and parent.children or {}, itemId) or parent
    end
    table.insert(children, ui.row({
      key = "globalmenu-back",
      height = ROW_HEIGHT,
      align = "center",
      gap = 8,
      paddingH = 10,
      radius = 6,
      fill = "primary/0.10",
      onClick = goBack,
    }, {
      ui.glyph({ name = "chevron-left", size = 14, color = "primary" }),
      ui.label({ text = parent and parent.label or title, color = "primary", fontWeight = "semibold" }),
      ui.box({ flexGrow = 1 }),
      ui.label({ text = "Back", color = "on_surface/0.45", fontSize = 11 }),
    }))
    table.insert(children, ui.separator({ thickness = 1, spacing = 4, color = "on_surface/0.12" }))
  else
    table.insert(children, ui.label({ text = title, fontWeight = "semibold", color = "on_surface", maxLines = 1 }))
    table.insert(children, ui.separator({ thickness = 1, spacing = 4, color = "on_surface/0.12" }))
  end

  for index, item in ipairs(items) do
    table.insert(children, renderItem(item, index))
  end

  if #items == 0 then
    table.insert(children, ui.label({ text = "No items in this menu", color = "on_surface/0.55" }))
  end

  panel.render(ui.scroll({ width = "fill", height = "fill", padding = 8, gap = 3 }, children))
end

local function sync()
  snapshot = noctalia.state.get("globalmenu.snapshot")
  selectedMenuId = noctalia.state.get("globalmenu.selectedMenuId")
  windowId = snapshot and snapshot.window_id
end

function onOpen(_context)
  noctalia.state.set("globalmenu.panelOpen", true)
  navigation = {}
  pending = false
  sync()
  render()
end

function onClose()
  noctalia.state.set("globalmenu.panelOpen", false)
  navigation = {}
  pending = false
end

noctalia.state.watch("globalmenu.snapshot", function(_value)
  if snapshot ~= nil then
    sync()
    render()
  end
end)

noctalia.state.watch("globalmenu.selectedMenuId", function(_value)
  sync()
  navigation = {}
  render()
end)

function onKey(chord, pressed)
  if not pressed then return end
  if chord == "Left" or chord == "Escape" then
    if #navigation > 0 then goBack() else panel.close() end
  elseif chord == "Right" then
    local items = currentItems()
    local first = items[1]
    if first and first.kind == "submenu" then enterSubmenu(first) end
  end
end
