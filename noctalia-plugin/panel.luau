--!nonstrict
-- Modern cascading menu surface for the focused application's native menu tree.

local snapshot = nil
local selectedMenuId = nil
local windowId = nil
local openPath = {}
local focusedDepth = 1
local focusedItemId = nil
local pending = false
local isOpen = false
local panelRect = nil
local outputGeometry = nil
local CLI = noctalia.expandPath("~/.local/bin/globalmenuctl")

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

  return {
    surface = "surface",
    text = "on_surface",
    muted = "on_surface/0.58",
    hover = "on_surface/0.07",
    active = "primary/0.16",
    border = "on_surface/0.14",
    separator = "on_surface/0.13",
    accent = "primary",
  }
end

local function getMenuSnapshot()
  local response = snapshot and snapshot.menu
  if response == nil or response.result ~= "menu_snapshot" or response.data == nil then
    return nil
  end
  return response.data.snapshot or response.data
end

local function findItem(items, wantedId)
  if wantedId == nil then return nil end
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

local function hasChildren(item)
  return item ~= nil and type(item.children) == "table" and #item.children > 0
end

local function hasVisibleChildren(item)
  return item ~= nil and #visibleItems(item.children) > 0
end

local function isSubmenu(item)
  return item ~= nil and (item.kind == "submenu" or hasChildren(item))
end

local pendingSubmenus = {}
local pendingSubmenuCallbacks = {}
local openedSubmenus = {}

local function findInColumn(items, wantedId)
  for _, item in ipairs(items or {}) do
    if item.id == wantedId then return item end
  end
  return nil
end

local function getColumns()
  local root = selectedRoot()
  if root == nil then return {} end

  local columns = { visibleItems(root.children) }
  local sourceItems = root.children or {}

  for _, itemId in ipairs(openPath) do
    local parent = findInColumn(visibleItems(sourceItems), itemId)
    if parent == nil or (not hasVisibleChildren(parent)
      and not pendingSubmenus[itemId] and not openedSubmenus[itemId]) then
      break
    end
    sourceItems = parent.children
    table.insert(columns, visibleItems(sourceItems))
  end

  return columns
end

local function firstActionable(items)
  for _, item in ipairs(items or {}) do
    if item.kind ~= "separator" and item.enabled ~= false then
      return item
    end
  end
  return nil
end

local render
local requestDynamicSubmenu
local setOpenPath

local function pathContains(path, itemId)
  for _, value in ipairs(path or {}) do
    if value == itemId then return true end
  end
  return false
end

local function closeDynamicSubmenu(itemId, targetWindowId)
  if itemId == nil or targetWindowId == nil or not openedSubmenus[itemId]
    or pendingSubmenus[itemId] then
    return
  end

  pendingSubmenus[itemId] = true
  local accepted = noctalia.runAsync(
    { CLI, "close-submenu", tostring(targetWindowId), tostring(itemId) },
    function(result)
      pendingSubmenus[itemId] = nil
      if windowId ~= targetWindowId then return end
      if result ~= nil and result.exitCode == 0 then
        openedSubmenus[itemId] = nil
      else
        openedSubmenus[itemId] = nil
      end
      if render then render() end
    end
  )

  if not accepted then
    pendingSubmenus[itemId] = nil
    openedSubmenus[itemId] = nil
  end
end

local function closeRemovedSubmenus(previousPath, nextPath, targetWindowId)
  for index = #(previousPath or {}), 1, -1 do
    local itemId = previousPath[index]
    if nextPath[index] ~= itemId then
      local openedId = noctalia.state.get("globalmenu.opened." .. tostring(index))
      local pendingId = noctalia.state.get("globalmenu.pending." .. tostring(index))
      if openedId ~= itemId and pendingId ~= itemId then
        closeDynamicSubmenu(itemId, targetWindowId)
      end
    end
  end
end

local function closeCascadeFrom(firstDepth)
  for depth = firstDepth, 3 do
    local itemId = noctalia.state.get("globalmenu.opened." .. tostring(depth))
    local pendingId = noctalia.state.get("globalmenu.pending." .. tostring(depth))
    if itemId ~= nil and windowId ~= nil then
      noctalia.runAsync({ CLI, "close-submenu", tostring(windowId), tostring(itemId) }, function(_result) end)
      noctalia.state.set("globalmenu.opened." .. tostring(depth), nil)
    end
    if pendingId ~= nil then
      if pendingId ~= itemId and windowId ~= nil then
        noctalia.runAsync({ CLI, "close-submenu", tostring(windowId), tostring(pendingId) }, function(_result) end)
      end
      noctalia.state.set("globalmenu.pending." .. tostring(depth), nil)
    end
    noctalia.layer.hide("submenu" .. tostring(depth))
    noctalia.state.set("globalmenu.cascade." .. tostring(depth), nil)
  end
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
  local limit = math.min(720, availableHeight or 720)
  return math.clamp(height, 34, math.max(34, limit))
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
  local width = 240
  local height = menuHeight(childItems, rowHeight, output.height - 32)
  local x = parentRect.x + parentRect.w
  if x + width > output.x + output.width then
    x = parentRect.x - width
  end
  x = math.clamp(x, output.x, math.max(output.x, output.x + output.width - width))
  local y = cursor and cursor.y - (rowHeight / 2) or parentRect.y + 8 + rowOffset(items, index, rowHeight)
  y = math.clamp(y, output.y, math.max(output.y, output.y + output.height - height))
  return { x = x, y = y, w = width, h = height }
end

local function readPanelGeometry(callback)
  local accepted = noctalia.runAsync({ "hyprctl", "-j", "layers" }, function(result)
    if result == nil or result.exitCode ~= 0 then
      callback(nil, nil)
      return
    end

    local ok, data = pcall(noctalia.json.decode, result.stdout or "")
    if not ok or type(data) ~= "table" then
      callback(nil, nil)
      return
    end

    local found = nil
    local foundOutput = nil
    local preferredOutput = noctalia.focusedOutputName()
    for outputName, outputData in pairs(data) do
      for _, level in pairs(outputData.levels or {}) do
        for _, surface in ipairs(level) do
          if surface.namespace == "noctalia-attached-panel" then
            if found == nil or outputName == preferredOutput then
              found = surface
              foundOutput = outputName
            end
            if outputName == preferredOutput then break end
          end
        end
        if foundOutput == preferredOutput then break end
      end
      if foundOutput == preferredOutput then break end
    end

    if found == nil then
      callback(nil, nil)
      return
    end

    local output = nil
    for _, candidate in ipairs(noctalia.outputs()) do
      if candidate.name == foundOutput then
        output = candidate
        break
      end
    end
    if output == nil then
      callback(nil, nil)
      return
    end

    callback({
      x = output.x + found.x,
      y = output.y + found.y,
      w = found.w,
      h = found.h,
    }, output)
  end)

  if not accepted then callback(nil, nil) end
end

local function configureSubmenuLayer(depth, items, rect, output, path)
  local layerState = {
    items = visibleItems(items),
    rect = rect,
    output = output,
    windowId = windowId,
    path = path,
    depth = depth + 1,
  }
  noctalia.state.set("globalmenu.cascade." .. tostring(depth), layerState)
  noctalia.layer.configure("submenu" .. tostring(depth), {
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
  noctalia.layer.show("submenu" .. tostring(depth))
end

local function openRootSubmenu(item, index, rootItems, focusChild)
  if item == nil or not isSubmenu(item) then
    closeCascadeFrom(1)
    return
  end

  setOpenPath(1, item, focusChild == true)
  closeCascadeFrom(1)

  requestDynamicSubmenu(item, function(updated)
    if not isOpen or openPath[1] ~= item.id then return end
    if updated == nil or not hasVisibleChildren(updated) then
      openPath = {}
      focusedDepth = 1
      focusedItemId = item.id
      noctalia.state.set("globalmenu.openPath", openPath)
      noctalia.state.set("globalmenu.focus", { depth = focusedDepth, itemId = focusedItemId })
      closeCascadeFrom(1)
      return
    end
    if focusChild then
      local child = firstActionable(visibleItems(updated.children))
      if child ~= nil then
        focusedDepth = 2
        focusedItemId = child.id
        noctalia.state.set("globalmenu.focus", { depth = focusedDepth, itemId = focusedItemId })
      end
    end

    readPanelGeometry(function(rect, output)
      if not isOpen or openPath[1] ~= item.id or rect == nil or output == nil then return end
      panelRect = rect
      outputGeometry = output
      local function placePopup(cursor)
        if not isOpen or openPath[1] ~= item.id then return end
        local children = visibleItems(updated.children)
        local density = noctalia.getConfig("density") or "compact"
        local rowHeight = density == "compact" and 27 or 30
        local popup = popupRect(rect, output, index, rootItems, children, cursor, rowHeight)
        noctalia.state.set("globalmenu.opened.1", item.id)
        configureSubmenuLayer(1, children, popup, output, { item.id })
      end
      if focusChild then
        placePopup(nil)
      else
        readCursorPosition(placePopup)
      end
    end)
  end)
end

setOpenPath = function(depth, item, focusChild)
  if item == nil or item.id == nil then return end

  local nextPath = {}
  for index = 1, depth - 1 do
    if openPath[index] ~= nil then
      nextPath[index] = openPath[index]
    end
  end

  if isSubmenu(item) then
    nextPath[depth] = item.id
  end
  closeRemovedSubmenus(openPath, nextPath, windowId)
  closeCascadeFrom(depth)
  openPath = nextPath

  if focusChild and hasChildren(item) then
    local child = firstActionable(visibleItems(item.children))
    if child ~= nil then
      focusedDepth = depth + 1
      focusedItemId = child.id
    else
      focusedDepth = depth
      focusedItemId = item.id
    end
  else
    focusedDepth = depth
    focusedItemId = item.id
  end

  noctalia.state.set("globalmenu.openPath", openPath)
  noctalia.state.set("globalmenu.focus", { depth = focusedDepth, itemId = focusedItemId })
  if render then render() end
end

requestDynamicSubmenu = function(item, onReady)
  if item == nil or item.kind ~= "submenu" or type(item.id) ~= "string"
    or windowId == nil then
    if onReady then onReady(item) end
    return
  end

  if hasVisibleChildren(item) then
    if onReady then onReady(item) end
    return
  end
  if pendingSubmenus[item.id] then
    if onReady then
      pendingSubmenuCallbacks[item.id] = pendingSubmenuCallbacks[item.id] or {}
      table.insert(pendingSubmenuCallbacks[item.id], onReady)
    end
    return
  end

  local requestWindowId = windowId
  pendingSubmenus[item.id] = true
  pendingSubmenuCallbacks[item.id] = {}
  local function finish(updated)
    local callbacks = pendingSubmenuCallbacks[item.id] or {}
    pendingSubmenuCallbacks[item.id] = nil
    if onReady then onReady(updated) end
    for _, callback in ipairs(callbacks) do callback(updated) end
  end
  local accepted = noctalia.runAsync(
    { CLI, "submenu", requestWindowId, item.id },
    function(result)
      pendingSubmenus[item.id] = nil
      if windowId ~= requestWindowId then
        pendingSubmenuCallbacks[item.id] = nil
        return
      end
      if result ~= nil and result.exitCode == 0 then
        openedSubmenus[item.id] = true
        local ok, response = pcall(noctalia.json.decode, result.stdout or "")
        local updated = nil
        if ok and type(response) == "table" and response.result == "menu_snapshot"
          and type(response.data) == "table" and type(response.data.snapshot) == "table" then
          local current = snapshot or {}
          current.menu = response
          snapshot = current
          noctalia.state.set("globalmenu.snapshot", current)
          updated = findItem(response.data.snapshot.items, item.id)
        end
        finish(updated or item)
        if render then render() end
      else
        openedSubmenus[item.id] = nil
        finish(nil)
        if render then render() end
      end
      if not isOpen or (item.id ~= selectedMenuId and not pathContains(openPath, item.id)) then
        closeDynamicSubmenu(item.id, requestWindowId)
      end
    end
  )

  if not accepted then
    pendingSubmenus[item.id] = nil
    openedSubmenus[item.id] = nil
    finish(nil)
    if render then render() end
  end
end

local function activate(item)
  if pending or item == nil or item.kind ~= "action" or item.action == nil
    or item.id == nil or item.enabled == false or windowId == nil then
    return
  end

  pending = true
  if render then render() end

  local accepted = noctalia.runAsync(
    { CLI, "activate", tostring(windowId), tostring(item.id) },
    function(result)
      pending = false
      if result ~= nil and result.exitCode == 0 then
        panel.close()
      elseif render then
        render()
      end
    end
  )

  if not accepted then
    pending = false
    if render then render() end
  end
end

local function activateOrOpen(depth, item, index, items, focusChild)
  if pending or item == nil or item.kind == "separator" or item.enabled == false then
    return
  end
  if isSubmenu(item) then
    if depth == 1 then
      local rootItems = items or getColumns()[1] or {}
      local itemIndex = index
      if itemIndex == nil then
        for i, candidate in ipairs(rootItems) do
          if candidate.id == item.id then itemIndex = i break end
        end
      end
      openRootSubmenu(item, itemIndex or 1, rootItems, focusChild)
    else
      setOpenPath(depth, item, focusChild == true)
      noctalia.state.set("globalmenu.openRequest", {
        depth = depth,
        itemId = item.id,
        focusChild = focusChild == true,
      })
    end
  else
    activate(item)
  end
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

local function renderItem(item, depth, index, items, colors, rowHeight)
  if item.kind == "separator" then
    return ui.separator({
      key = "globalmenu-separator-" .. tostring(depth) .. "-" .. tostring(index),
      thickness = 1,
      spacing = 3,
      color = colors.separator,
    })
  end

  local toggleKind, checked = itemToggle(item)
  local isFocused = focusedDepth == depth and focusedItemId == item.id
  local isOpenParent = openPath[depth] == item.id
  local enabled = item.enabled ~= false
    and (isSubmenu(item) or (item.kind == "action" and item.action ~= nil))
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

  local accelerator = item.accelerator
  if type(accelerator) == "string" and accelerator ~= "" then
    table.insert(children, ui.label({
      text = accelerator,
      fontSize = 11,
      color = colors.muted,
    }))
  end

  if isSubmenu(item) then
    table.insert(children, ui.glyph({
      name = "chevron-right",
      size = 14,
      color = colors.muted,
    }))
  end

  return ui.row({
    key = "globalmenu-item-" .. tostring(depth) .. "-" .. tostring(item.id or index),
    width = "fill",
    height = rowHeight,
    gap = 9,
    align = "center",
    paddingH = 9,
    paddingV = 1,
    radius = 7,
    fill = (isFocused or isOpenParent) and colors.active or nil,
    opacity = enabled and 1 or 0.62,
    onHover = function(state)
      if state == "true" and not pending then
        setOpenPath(depth, item, false)
        if isSubmenu(item) then
          openRootSubmenu(item, index, items)
        else
          closeCascadeFrom(depth)
        end
      end
    end,
    onClick = function()
      activateOrOpen(depth, item, index, items)
    end,
    tooltip = item.label,
  }, children)
end

render = function()
  if not isOpen then return end

  local colors = palette()
  local density = noctalia.getConfig("density") or "comfortable"
  local rowHeight = density == "compact" and 27 or 30
  local columns = getColumns()
  local items = columns[1] or {}
  local rows = {}

  for index, item in ipairs(items) do
    table.insert(rows, renderItem(item, 1, index, items, colors, rowHeight))
  end

  if #rows == 0 then
    table.insert(rows, ui.label({
      text = "No items",
      color = colors.muted,
      fontSize = 12,
    }))
  end

  panel.render(ui.column({
    width = "fill",
    fill = colors.surface,
    radius = 12,
    border = colors.border,
    borderWidth = 1,
    padding = 5,
    gap = 0,
  }, {
    ui.scroll({
      width = "fill",
      flexGrow = 1,
      padding = 0,
    }, {
      ui.column({
        width = "fill",
        gap = 1,
        padding = 3,
      }, rows),
    }),
  }))
end

local function sync()
  local previousMenuId = selectedMenuId
  local previousWindowId = windowId
  local nextSnapshot = noctalia.state.get("globalmenu.snapshot")
  local nextMenuId = noctalia.state.get("globalmenu.selectedMenuId")
  local nextWindowId = nextSnapshot and nextSnapshot.window_id

  if nextWindowId ~= previousWindowId then
    closeDynamicSubmenu(previousMenuId, previousWindowId)
    closeRemovedSubmenus(openPath, {}, previousWindowId)
    closeCascadeFrom(1)
    pendingSubmenus = {}
    pendingSubmenuCallbacks = {}
    openedSubmenus = {}
    openPath = {}
  end

  snapshot = nextSnapshot
  selectedMenuId = nextMenuId
  windowId = nextWindowId
end

local function pruneOpenPath()
  local root = selectedRoot()
  local sourceItems = root and root.children or {}
  local validPath = {}

  for _, itemId in ipairs(openPath) do
    local parent = findInColumn(visibleItems(sourceItems), itemId)
    if parent == nil or not hasChildren(parent) then break end
    table.insert(validPath, itemId)
    sourceItems = parent.children
  end

  closeRemovedSubmenus(openPath, validPath, windowId)
  if #validPath < #openPath then
    closeCascadeFrom(#validPath + 1)
  end
  openPath = validPath
  noctalia.state.set("globalmenu.openPath", openPath)
end

function onOpen(_context)
  isOpen = true
  pending = false
  openPath = {}
  focusedDepth = 1
  focusedItemId = nil
  sync()

  local root = selectedRoot()
  local first = firstActionable(visibleItems(root and root.children or {}))
  if first ~= nil then focusedItemId = first.id end
  noctalia.state.set("globalmenu.openPath", openPath)
  noctalia.state.set("globalmenu.focus", { depth = focusedDepth, itemId = focusedItemId })
  requestDynamicSubmenu(root, function(_updated)
    sync()
    render()
  end)

  noctalia.state.set("globalmenu.panelOpen", true)
  render()
end

function onClose()
  closeDynamicSubmenu(selectedMenuId, windowId)
  closeRemovedSubmenus(openPath, {}, windowId)
  closeCascadeFrom(1)
  isOpen = false
  pending = false
  openPath = {}
  focusedDepth = 1
  focusedItemId = nil
  noctalia.state.set("globalmenu.openPath", {})
  noctalia.state.set("globalmenu.focus", nil)
  noctalia.state.set("globalmenu.openRequest", nil)
  noctalia.state.set("globalmenu.panelOpen", false)
end

noctalia.state.watch("globalmenu.snapshot", function(_value)
  if not isOpen then return end
  sync()
  pruneOpenPath()
  render()
end)

noctalia.state.watch("globalmenu.selectedMenuId", function(_value)
  if not isOpen then return end
  local previousMenuId = selectedMenuId
  local previousWindowId = windowId
  sync()
  if previousWindowId == windowId and previousMenuId ~= selectedMenuId then
    closeDynamicSubmenu(previousMenuId, previousWindowId)
  end
  closeRemovedSubmenus(openPath, {}, windowId)
  closeCascadeFrom(1)
  openPath = {}
  focusedDepth = 1
  local root = selectedRoot()
  local first = firstActionable(visibleItems(root and root.children or {}))
  focusedItemId = first and first.id or nil
  noctalia.state.set("globalmenu.openPath", openPath)
  noctalia.state.set("globalmenu.focus", { depth = focusedDepth, itemId = focusedItemId })
  requestDynamicSubmenu(root, function(_updated)
    sync()
    render()
  end)
  render()
end)

noctalia.state.watch("globalmenu.openPath", function(value)
  if not isOpen or type(value) ~= "table" then return end
  openPath = value
  render()
end)

noctalia.state.watch("globalmenu.focus", function(value)
  if not isOpen or type(value) ~= "table" then return end
  focusedDepth = value.depth or 1
  focusedItemId = value.itemId
  render()
end)

local function moveFocus(delta)
  local columns = getColumns()
  local items = columns[focusedDepth] or columns[1] or {}
  local selectable = {}

  for _, item in ipairs(items) do
    if item.kind ~= "separator" then
      table.insert(selectable, item)
    end
  end
  if #selectable == 0 then return end

  local currentIndex = 0
  for index, item in ipairs(selectable) do
    if item.id == focusedItemId then
      currentIndex = index
      break
    end
  end

  local nextIndex = currentIndex + delta
  if nextIndex < 1 then nextIndex = #selectable end
  if nextIndex > #selectable then nextIndex = 1 end
  setOpenPath(focusedDepth, selectable[nextIndex], false)
end

function onKey(chord, pressed)
  if not pressed or not isOpen or pending then return end

  local columns = getColumns()
  local currentItems = columns[focusedDepth] or columns[1] or {}
  local focused = findInColumn(currentItems, focusedItemId)

  if chord == "Down" then
    moveFocus(1)
  elseif chord == "Up" then
    moveFocus(-1)
  elseif chord == "Right" then
    if focused ~= nil and isSubmenu(focused) then
      local index = nil
      for i, candidate in ipairs(currentItems) do
        if candidate.id == focused.id then index = i break end
      end
      activateOrOpen(focusedDepth, focused, index, currentItems, true)
    end
  elseif chord == "Left" then
    if focusedDepth > 1 then
      local parentId = openPath[focusedDepth - 1]
      local nextPath = {}
      for index = 1, focusedDepth - 2 do
        nextPath[index] = openPath[index]
      end
      closeRemovedSubmenus(openPath, nextPath, windowId)
      closeCascadeFrom(focusedDepth - 1)
      openPath = nextPath
      focusedDepth = focusedDepth - 1
      focusedItemId = parentId
      noctalia.state.set("globalmenu.openPath", openPath)
      noctalia.state.set("globalmenu.focus", { depth = focusedDepth, itemId = focusedItemId })
      render()
    else
      panel.close()
    end
  elseif chord == "Return" then
    if focused ~= nil then
      local index = nil
      for i, candidate in ipairs(currentItems) do
        if candidate.id == focused.id then index = i break end
      end
      activateOrOpen(focusedDepth, focused, index, currentItems, true)
    end
  end
end

function update()
  -- State is event-driven; no polling is needed for menu navigation.
end

sync()
