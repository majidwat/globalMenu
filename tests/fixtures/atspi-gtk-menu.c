#include <gtk/gtk.h>
#include <stdio.h>
#include <stdlib.h>

static gboolean toggle_active(gpointer user_data) {
    GtkCheckMenuItem *item = GTK_CHECK_MENU_ITEM(user_data);
    gtk_check_menu_item_set_active(item, !gtk_check_menu_item_get_active(item));
    return G_SOURCE_CONTINUE;
}

static void on_activate(GtkMenuItem *item, gpointer user_data) {
    (void)item;
    (void)user_data;
    const char *marker = g_getenv("GLOBALMENU_ATSPI_MARKER");
    if (marker == NULL || marker[0] == '\0') {
        return;
    }
    FILE *file = fopen(marker, "w");
    if (file != NULL) {
        fputs("activated", file);
        fclose(file);
    }
}

int main(int argc, char **argv) {
    gtk_init(&argc, &argv);

    GtkWidget *window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    gtk_window_set_title(GTK_WINDOW(window), "GlobalMenu AT-SPI Fixture");
    gtk_window_set_default_size(GTK_WINDOW(window), 480, 160);
    g_signal_connect(window, "destroy", G_CALLBACK(gtk_main_quit), NULL);

    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    GtkWidget *menu_bar = gtk_menu_bar_new();

    GtkWidget *file_item = gtk_menu_item_new_with_label("File");
    GtkWidget *file_menu = gtk_menu_new();
    GtkWidget *tools_item = gtk_menu_item_new_with_label("Advanced");
    GtkWidget *tools_menu = gtk_menu_new();
    GtkWidget *marker_item = gtk_menu_item_new_with_label("Activate Marker");
    g_signal_connect(marker_item, "activate", G_CALLBACK(on_activate), NULL);
    gtk_menu_shell_append(GTK_MENU_SHELL(tools_menu), marker_item);
    gtk_menu_item_set_submenu(GTK_MENU_ITEM(tools_item), tools_menu);
    gtk_menu_shell_append(GTK_MENU_SHELL(file_menu), tools_item);
    gtk_menu_item_set_submenu(GTK_MENU_ITEM(file_item), file_menu);
    gtk_menu_shell_append(GTK_MENU_SHELL(menu_bar), file_item);

    const char *menu_names[] = { "Window", "Tools", "Table", "Help" };
    for (guint index = 0; index < G_N_ELEMENTS(menu_names); index++) {
        GtkWidget *top_item = gtk_menu_item_new_with_label(menu_names[index]);
        GtkWidget *submenu = gtk_menu_new();
        char *child_label = g_strdup_printf("%s Action", menu_names[index]);
        GtkWidget *child = gtk_menu_item_new_with_label(child_label);
        g_free(child_label);
        gtk_menu_shell_append(GTK_MENU_SHELL(submenu), child);
        gtk_menu_item_set_submenu(GTK_MENU_ITEM(top_item), submenu);
        gtk_menu_shell_append(GTK_MENU_SHELL(menu_bar), top_item);
    }

    GtkWidget *event_item = gtk_check_menu_item_new_with_label("Event Toggle");
    gtk_menu_shell_append(GTK_MENU_SHELL(file_menu), event_item);
    g_timeout_add(500, toggle_active, event_item);
    gtk_box_pack_start(GTK_BOX(box), menu_bar, FALSE, FALSE, 0);
    gtk_container_add(GTK_CONTAINER(window), box);

    gtk_widget_show_all(window);
    gtk_main();
    return 0;
}
