--!nonstrict
-- Native application menus rendered directly in the Noctalia bar.
-- Submenus are navigated in-place because bar widgets are clipped to one row;
-- no launcher icon or separate menu panel is required.

local snapshot = noctalia.state.get("globalmenu.snapshot")
local errorMessage = noctalia.state.get("globalmenu.error")
local navigation = {}
local pending = false
local requestGeneration = 0

local function responseError(response)
  if response and response.result == "error" and response.data then
    return response.data.message or response.data.code or "Global Menu request failed."
  end
  return nil
end

local function menuFromResponse(response)
  if response and response.result == "menu_snapshot" and response.data then
    -- The daemon currently returns the menu snapshot directly in data.
    -- Accept the older nested data.snapshot envelope as well.
    return response.data.snapshot or response.data
  end
  return nil
end

local function focusedWindow()
  local response = snapshot and snapshot.window
  if response == nil then
    return nil
  end

  -- globalmenuctl snapshot returns the focused window as a plain object.
  -- Older focused-window IPC responses wrapped it in data.window.
  if response.result == "focused_window" and response.data then
    return response.data.window
  end
  if response.focused == true or response.id ~= nil or response.title ~= nil then
    return response
  end
  return nil
end

local function currentMenu()
  return menuFromResponse(snapshot and snapshot.menu)
end

local function findItem(items, wantedId)
  for _, item in ipairs(items or {}) do
    if item.id == wantedId then
      return item
    end
    local found = findItem(item.children, wantedId)
    if found ~= nil then
      return found
    end
  end
  return nil
end

local function currentItems()
  local menu = currentMenu()
  if menu == nil then
    return {}
  end
  if #navigation > 0 then
    local parent = findItem(menu.items, navigation[#navigation].itemId)
    return parent and parent.children or {}
  end
  return menu.items or {}
end

local function runClient(args, onSuccess)
  local accepted = noctalia.runAsync(args, function(result)
    if result.exitCode ~= 0 then
      errorMessage = result.stderr ~= "" and result.stderr or "Global Menu command failed."
      noctalia.state.set("globalmenu.error", errorMessage)
      pending = false
      render()
      return
    end
    if result.stdoutTruncated then
      errorMessage = "Global Menu response was truncated."
      noctalia.state.set("globalmenu.error", errorMessage)
      pending = false
      render()
      return
    end
    local value, decodeError = noctalia.json.decode(result.stdout)
    if value == nil then
      errorMessage = decodeError or "Invalid Global Menu response."
      noctalia.state.set("globalmenu.error", errorMessage)
      pending = false
      render()
      return
    end
    local message = responseError(value)
    if message then
      errorMessage = message
      noctalia.state.set("globalmenu.error", message)
      pending = false
      render()
      return
    end
    errorMessage = nil
    noctalia.state.set("globalmenu.error", nil)
    onSuccess(value)
  end, 6000)
  if not accepted then
    errorMessage = "Could not start globalmenuctl. Check the daemon and PATH."
    noctalia.state.set("globalmenu.error", errorMessage)
    pending = false
    render()
  end
end

local function refresh()
  requestGeneration += 1
  local generation = requestGeneration
  runClient({ "globalmenuctl", "snapshot" }, function(value)
    if generation ~= requestGeneration then
      return
    end
    local oldWindow = snapshot and snapshot.window_id
    snapshot = value
    if oldWindow ~= value.window_id then
      navigation = {}
    end
    pending = false
    noctalia.state.set("globalmenu.snapshot", value)
    render()
  end)
end

local function activate(item)
  local windowId = snapshot and snapshot.window_id
  if windowId == nil or item.id == nil or pending then
    return
  end
  pending = true
  render()
  runClient({ "globalmenuctl", "activate", windowId, item.id }, function(_value)
    pending = false
    navigation = {}
    refresh()
  end)
end

local function openSubmenu(item)
  local windowId = snapshot and snapshot.window_id
  if windowId == nil or item.id == nil or pending then
    return
  end
  local generation = requestGeneration
  local previousMenu = snapshot.menu
  pending = true
  render()
  runClient({ "globalmenuctl", "submenu", windowId, item.id }, function(response)
    if generation ~= requestGeneration or snapshot == nil or snapshot.window_id ~= windowId then
      pending = false
      return
    end
    if menuFromResponse(response) ~= nil then
      table.insert(navigation, {
        menu = previousMenu,
        itemId = item.id,
        label = item.label or "Menu",
      })
      snapshot.menu = response
      noctalia.state.set("globalmenu.snapshot", snapshot)
    end
    pending = false
    render()
  end)
end

local function goBack()
  if pending or #navigation == 0 then
    return
  end
  local previous = table.remove(navigation)
  if previous and previous.menu then
    snapshot.menu = previous.menu
    noctalia.state.set("globalmenu.snapshot", snapshot)
  end
  render()
end

local function visibleItems(items)
  local result = {}
  for _, item in ipairs(items or {}) do
    if item.visible ~= false then
      if item.kind == "section" then
        for _, child in ipairs(visibleItems(item.children)) do
          table.insert(result, child)
        end
      elseif item.kind ~= "separator" then
        table.insert(result, item)
      end
    end
  end
  return result
end

local function makeButton(item, depth)
  local label = item.label or "Menu"
  if item.toggle and item.toggle.check then
    label = (item.toggle.check.checked and "☑ " or "☐ ") .. label
  elseif item.toggle and item.toggle.radio then
    label = (item.toggle.radio.checked and "◉ " or "○ ") .. label
  end
  if item.kind == "submenu" then
    label ..= "  ›"
  end
  return ui.button({
    key = tostring(depth) .. "-" .. tostring(item.id or label),
    text = label,
    variant = "ghost",
    enabled = item.enabled ~= false and not pending,
    selected = false,
    tooltip = item.accelerator and (label .. " (" .. item.accelerator .. ")") or label,
    onClick = function()
      if item.kind == "submenu" then
        openSubmenu(item)
      elseif item.kind == "action" and item.action ~= nil then
        activate(item)
      end
    end,
  })
end

function render()
  local window = focusedWindow()
  local items = visibleItems(currentItems())
  local children = {}

  if #navigation > 0 then
    table.insert(children, ui.button({
      key = "globalmenu-back",
      text = "‹ " .. navigation[#navigation].label,
      variant = "ghost",
      enabled = not pending,
      tooltip = "Back to the previous menu",
      onClick = goBack,
    }))
  end

  for index, item in ipairs(items) do
    table.insert(children, makeButton(item, index))
  end

  local container = barWidget.isVertical() and ui.column or ui.row
  barWidget.setVisible(window ~= nil and #items > 0)
  barWidget.render(container({ gap = 2, align = "center" }, children))
  if errorMessage then
    barWidget.setTooltip(errorMessage)
  elseif window then
    barWidget.setTooltip(window.title or "Application menu")
  else
    barWidget.setTooltip("No focused application menu")
  end
end

noctalia.state.watch("globalmenu.snapshot", function(value)
  local oldWindow = snapshot and snapshot.window_id
  snapshot = value
  if oldWindow ~= nil and value ~= nil and oldWindow ~= value.window_id then
    navigation = {}
    pending = false
    requestGeneration += 1
  elseif value == nil then
    navigation = {}
    pending = false
  end
  render()
end)

noctalia.state.watch("globalmenu.error", function(value)
  errorMessage = value
  render()
end)

function update()
  render()
end

function onClick()
  -- The menu is rendered inline; the widget background has no panel action.
end
