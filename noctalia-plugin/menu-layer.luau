--!nonstrict
-- Shared renderer for independently positioned cascading submenu layers.

local M = {}
local CLI = noctalia.expandPath("~/.local/bin/globalmenuctl")
local LAYER_WIDTH = 240
local MAX_HEIGHT = 720
local function getRowHeight()
  return (noctalia.getConfig("density") or "compact") == "compact" and 27 or 30
end

local function palette()
  local appearance = noctalia.getConfig("appearance") or "system"
  if appearance == "light" then
    return {
      surface = "#FFFFFF",
      text = "#202534",
      muted = "#697386",
      hover = "#F0F3F8",
      active = "#E6EDFA",
      border = "#DCE2EC",
      separator = "#E3E7EE",
      accent = "#315EA8",
    }
  elseif appearance == "dark" then
    return {
      surface = "#20242D",
      text = "#EEF1F7",
      muted = "#A5ADBC",
      hover = "#2B313D",
      active = "#35445D",
      border = "#3A414F",
      separator = "#3A414F",
      accent = "#A9C7FF",
    }
  end

  local dark = noctalia.isDarkMode()
  return {
    surface = noctalia.getColor("surface") or (dark and "#20242D" or "#FFFFFF"),
    text = noctalia.getColor("on_surface") or (dark and "#EEF1F7" or "#202534"),
    muted = noctalia.getColor("on_surface_variant") or (dark and "#A5ADBC" or "#697386"),
    hover = noctalia.getColor("surface_container_high") or (dark and "#2B313D" or "#F0F3F8"),
    active = noctalia.getColor("primary_container") or (dark and "#35445D" or "#E6EDFA"),
    border = noctalia.getColor("outline_variant") or (dark and "#3A414F" or "#DCE2EC"),
    separator = noctalia.getColor("outline_variant") or (dark and "#3A414F" or "#E3E7EE"),
    accent = noctalia.getColor("primary") or (dark and "#A9C7FF" or "#315EA8"),
  }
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

local function hasChildren(item)
  return item ~= nil and type(item.children) == "table" and #item.children > 0
end

local function hasVisibleChildren(item)
  return item ~= nil and #visibleItems(item.children) > 0
end

local function pathContains(path, itemId)
  for _, value in ipairs(path or {}) do
    if value == itemId then return true end
  end
  return false
end

local function isSubmenu(item)
  return item ~= nil and (item.kind == "submenu" or hasChildren(item))
end

local function findItem(items, wantedId)
  for _, item in ipairs(items or {}) do
    if item.id == wantedId then return item end
    local found = findItem(item.children, wantedId)
    if found ~= nil then return found end
  end
  return nil
end

local function rowOffset(items, index, rowHeight)
  local offset = 0
  for i = 1, index - 1 do
    offset = offset + (items[i].kind == "separator" and 8 or rowHeight) + 1
  end
  return offset
end

local function menuHeight(items, rowHeight, availableHeight)
  local height = 16
  for _, item in ipairs(items or {}) do
    height = height + (item.kind == "separator" and 8 or rowHeight) + 1
  end
  local limit = math.min(MAX_HEIGHT, availableHeight or MAX_HEIGHT)
  return math.clamp(height, 34, math.max(34, limit))
end

local function closeNative(itemId, windowId)
  if type(itemId) ~= "string" or type(windowId) ~= "string" then return end
  noctalia.runAsync({ CLI, "close-submenu", windowId, itemId }, function(_result) end)
end

local function hideLayer(depth)
  if depth >= 1 and depth <= 3 then
    noctalia.layer.hide("submenu" .. tostring(depth))
    noctalia.state.set("globalmenu.cascade." .. tostring(depth), nil)
  end
end

local function closeFrom(depth, windowId)
  for layerDepth = depth, 3 do
    local openedId = noctalia.state.get("globalmenu.opened." .. tostring(layerDepth))
    local pendingId = noctalia.state.get("globalmenu.pending." .. tostring(layerDepth))
    if openedId ~= nil then
      closeNative(openedId, windowId)
      noctalia.state.set("globalmenu.opened." .. tostring(layerDepth), nil)
    end
    if pendingId ~= nil then
      if pendingId ~= openedId then closeNative(pendingId, windowId) end
      noctalia.state.set("globalmenu.pending." .. tostring(layerDepth), nil)
    end
    hideLayer(layerDepth)
  end
end

local function readCursorPosition(callback)
  local accepted = noctalia.runAsync({ "hyprctl", "-j", "cursorpos" }, function(result)
    if result == nil or result.exitCode ~= 0 then
      callback(nil)
      return
    end
    local ok, position = pcall(noctalia.json.decode, result.stdout or "")
    if ok and type(position) == "table" and type(position.x) == "number" and type(position.y) == "number" then
      callback(position)
    else
      callback(nil)
    end
  end)
  if not accepted then callback(nil) end
end

local function popupRect(parentRect, output, index, items, childItems, cursor, rowHeight)
  local height = menuHeight(childItems, rowHeight, output.height - 32)
  local x = parentRect.x + parentRect.w
  if x + LAYER_WIDTH > output.x + output.width then
    x = parentRect.x - LAYER_WIDTH
  end
  x = math.clamp(x, output.x, math.max(output.x, output.x + output.width - LAYER_WIDTH))

  local y = cursor and cursor.y - (rowHeight / 2) or parentRect.y + 8 + rowOffset(items, index, rowHeight)
  y = math.clamp(y, output.y, math.max(output.y, output.y + output.height - height))

  return { x = x, y = y, w = LAYER_WIDTH, h = height }
end

local function configureLayer(depth, rect, output)
  local id = "submenu" .. tostring(depth)
  noctalia.layer.configure(id, {
    layer = "overlay",
    anchors = { "top", "left" },
    width = rect.w,
    height = rect.h,
    margins = {
      left = math.floor(rect.x - output.x),
      top = math.floor(rect.y - output.y),
    },
    exclusiveZone = 0,
    keyboard = "none",
    clickThrough = false,
    output = output.name,
  })
  noctalia.layer.show(id)
end

local function publishSnapshot(response)
  if type(response) ~= "table" or response.result ~= "menu_snapshot" then return end
  local current = noctalia.state.get("globalmenu.snapshot") or {}
  current.menu = response
  noctalia.state.set("globalmenu.snapshot", current)
end

local function requestChildren(item, state, callback)
  if hasVisibleChildren(item) then
    callback(item)
    return
  end
  if type(item.id) ~= "string" or type(state.windowId) ~= "string" then
    callback(nil)
    return
  end

  local accepted = noctalia.runAsync({ CLI, "submenu", state.windowId, item.id }, function(result)
    if result == nil or result.exitCode ~= 0 then
      callback(nil)
      return
    end
    local ok, response = pcall(noctalia.json.decode, result.stdout or "")
    if not ok or type(response) ~= "table" or response.result ~= "menu_snapshot"
      or type(response.data) ~= "table" or type(response.data.snapshot) ~= "table" then
      callback(nil)
      return
    end
    publishSnapshot(response)
    local updated = findItem(response.data.snapshot.items, item.id)
    callback(updated)
  end)
  if not accepted then callback(nil) end
end

local function firstActionable(items)
  for _, item in ipairs(items or {}) do
    if item.kind ~= "separator" and item.enabled ~= false then return item end
  end
  return nil
end

local function itemToggle(item)
  local toggle = item and item.toggle
  if type(toggle) ~= "table" then return nil, nil end
  if type(toggle.check) == "table" then
    return "check", toggle.check.checked == true
  elseif type(toggle.radio) == "table" then
    return "radio", toggle.radio.checked == true
  end
  return nil, nil
end

local function activate(item, state)
  if item == nil or item.kind ~= "action" or item.action == nil
    or item.enabled == false or state.windowId == nil then
    return
  end
  noctalia.runAsync({ CLI, "activate", state.windowId, item.id }, function(result)
    if result ~= nil and result.exitCode == 0 then
      closeFrom(1, state.windowId)
      noctalia.togglePanel("majidwat/globalmenu:menu")
    end
  end)
end

local function openChild(depth, item, index, items, state, focusChild)
  if not isSubmenu(item) or depth >= 4 then
    closeFrom(depth, state.windowId)
    return
  end
  local pendingKey = "globalmenu.pending." .. tostring(depth)
  local pendingId = noctalia.state.get(pendingKey)
  if pendingId == item.id then return end
  if pendingId ~= nil then
    closeNative(pendingId, state.windowId)
    noctalia.state.set(pendingKey, nil)
  end

  local previousId = noctalia.state.get("globalmenu.opened." .. tostring(depth))
  if previousId ~= nil and previousId ~= item.id then
    closeNative(previousId, state.windowId)
    noctalia.state.set("globalmenu.opened." .. tostring(depth), nil)
  end

  closeFrom(depth + 1, state.windowId)
  noctalia.state.set(pendingKey, item.id)
  requestChildren(item, state, function(updated)
    if not hasVisibleChildren(updated) then
      if noctalia.state.get("globalmenu.pending." .. tostring(depth)) == item.id then
        noctalia.state.set("globalmenu.pending." .. tostring(depth), nil)
      end
      noctalia.state.set("globalmenu.openPath", state.path or {})
      closeFrom(depth, state.windowId)
      return
    end
    local currentPath = noctalia.state.get("globalmenu.openPath")
    if noctalia.state.get("globalmenu.panelOpen") ~= true
      or not pathContains(currentPath, item.id) then
      if noctalia.state.get("globalmenu.pending." .. tostring(depth)) == item.id then
        noctalia.state.set("globalmenu.pending." .. tostring(depth), nil)
      end
      closeNative(item.id, state.windowId)
      return
    end

    local function placePopup(cursor)
      local currentPath = noctalia.state.get("globalmenu.openPath")
      if noctalia.state.get("globalmenu.panelOpen") ~= true
        or not pathContains(currentPath, item.id) then
        if noctalia.state.get("globalmenu.pending." .. tostring(depth)) == item.id then
          noctalia.state.set("globalmenu.pending." .. tostring(depth), nil)
        end
        closeNative(item.id, state.windowId)
        return
      end
      local childDepth = depth + 1
      local children = visibleItems(updated.children)
      local rowHeight = getRowHeight()
      local rect = popupRect(state.rect, state.output, index, items, children, cursor, rowHeight)
      local path = {}
      for _, id in ipairs(state.path or {}) do table.insert(path, id) end
      table.insert(path, item.id)
      if focusChild then
        local first = firstActionable(children)
        if first ~= nil then
          noctalia.state.set("globalmenu.focus", { depth = childDepth, itemId = first.id })
        end
      end

      local childState = {
        items = children,
        rect = rect,
        output = state.output,
        windowId = state.windowId,
        path = path,
        depth = childDepth,
      }
      noctalia.state.set("globalmenu.opened." .. tostring(depth), item.id)
      noctalia.state.set("globalmenu.pending." .. tostring(depth), nil)
      noctalia.state.set("globalmenu.cascade." .. tostring(depth), childState)
      noctalia.state.set("globalmenu.openPath", path)
      noctalia.layer.configure("submenu" .. tostring(depth), {
        layer = "overlay",
        anchors = { "top", "left" },
        width = rect.w,
        height = rect.h,
        margins = {
          left = math.floor(rect.x - state.output.x),
          top = math.floor(rect.y - state.output.y),
        },
        exclusiveZone = 0,
        keyboard = "none",
        clickThrough = false,
        output = state.output.name,
      })
      noctalia.layer.show("submenu" .. tostring(depth))
    end
    if focusChild then
      placePopup(nil)
    else
      readCursorPosition(placePopup)
    end
  end)
end

local function renderItem(depth, item, index, items, state, colors, rowHeight)
  if item.kind == "separator" then
    return ui.separator({
      key = "cascade-separator-" .. tostring(depth) .. "-" .. tostring(index),
      thickness = 1,
      spacing = 3,
      color = colors.separator,
    })
  end

  local toggleKind, checked = itemToggle(item)
  local focus = noctalia.state.get("globalmenu.focus")
  local isFocused = focus ~= nil and focus.depth == depth and focus.itemId == item.id
  local isOpen = noctalia.state.get("globalmenu.opened." .. tostring(depth)) == item.id
  local expandable = isSubmenu(item) and depth < 4
  local enabled = item.enabled ~= false
    and (expandable or (item.kind == "action" and item.action ~= nil))
  local labelColor = enabled and colors.text or colors.muted
  local marker = ""

  if toggleKind == "check" then
    marker = checked and "☑" or "☐"
  elseif toggleKind == "radio" then
    marker = checked and "●" or "○"
  end

  local children = {
    ui.label({
      text = marker,
      width = 18,
      fontSize = 13,
      color = isFocused and colors.accent or labelColor,
      textAlign = "center",
    }),
    ui.label({
      text = item.label or "",
      flexGrow = 1,
      maxLines = 1,
      color = labelColor,
    }),
  }

  if type(item.accelerator) == "string" and item.accelerator ~= "" then
    table.insert(children, ui.label({
      text = item.accelerator,
      fontSize = 11,
      color = colors.muted,
    }))
  end

  if expandable then
    table.insert(children, ui.glyph({
      name = "chevron-right",
      size = 14,
      color = colors.muted,
    }))
  end

  return ui.row({
    key = "cascade-item-" .. tostring(depth) .. "-" .. tostring(item.id or index),
    width = "fill",
    height = rowHeight,
    gap = 9,
    align = "center",
    paddingH = 9,
    paddingV = 1,
    radius = 7,
    fill = (isFocused or isOpen) and colors.active or nil,
    opacity = enabled and 1 or 0.62,
    onHover = function(hovered)
      if hovered ~= "true" then return end
      noctalia.state.set("globalmenu.focus", { depth = depth, itemId = item.id })
      local path = {}
      for _, id in ipairs(state.path or {}) do table.insert(path, id) end
      if expandable then
        table.insert(path, item.id)
      end
      noctalia.state.set("globalmenu.openPath", path)
      if expandable then
        openChild(depth, item, index, items, state)
      else
        closeFrom(depth, state.windowId)
      end
    end,
    onClick = function()
      noctalia.state.set("globalmenu.focus", { depth = depth, itemId = item.id })
      if expandable then
        local path = {}
        for _, id in ipairs(state.path or {}) do table.insert(path, id) end
        table.insert(path, item.id)
        noctalia.state.set("globalmenu.openPath", path)
        openChild(depth, item, index, items, state)
      else
        noctalia.state.set("globalmenu.openPath", state.path or {})
        closeFrom(depth)
        activate(item, state)
      end
    end,
    tooltip = item.label,
  }, children)
end

function M.start(layerIndex)
  local depth = layerIndex + 1
  local stateKey = "globalmenu.cascade." .. tostring(layerIndex)
  local function render()
    local state = noctalia.state.get(stateKey)
    if type(state) ~= "table" then
      layer.render(ui.column({ width = "fill", height = "fill" }, {}))
      return
    end

    local colors = palette()
    local rowHeight = getRowHeight()
    local items = visibleItems(state.items)
    local rows = {}
    for index, item in ipairs(items) do
      table.insert(rows, renderItem(depth, item, index, items, state, colors, rowHeight))
    end
    if #rows == 0 then
      table.insert(rows, ui.label({ text = "No items", color = colors.muted, fontSize = 12 }))
    end

    layer.render(ui.column({
      width = "fill",
      height = "fill",
      fill = colors.surface,
      radius = 10,
      border = colors.border,
      borderWidth = 1,
      padding = 5,
      gap = 0,
    }, {
      ui.scroll({ width = "fill", height = "fill", padding = 0 }, {
        ui.column({ width = "fill", gap = 1, padding = 3 }, rows),
      }),
    }))
  end

  noctalia.state.watch(stateKey, render)
  noctalia.state.watch("globalmenu.focus", render)
  noctalia.state.watch("globalmenu.opened." .. tostring(depth), render)
  noctalia.state.watch("globalmenu.openRequest", function(request)
    if type(request) ~= "table" or request.depth ~= depth then return end
    noctalia.state.set("globalmenu.openRequest", nil)
    local state = noctalia.state.get(stateKey)
    if type(state) ~= "table" then return end
    local items = visibleItems(state.items)
    for index, item in ipairs(items) do
      if item.id == request.itemId then
        openChild(depth, item, index, items, state, request.focusChild == true)
        return
      end
    end
  end)
  render()
end

return M
