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
    GtkWidget *item = gtk_menu_item_new_with_label("Activate Marker");
    g_signal_connect(item, "activate", G_CALLBACK(on_activate), NULL);
    gtk_menu_shell_append(GTK_MENU_SHELL(menu_bar), item);

    GtkWidget *event_item = gtk_check_menu_item_new_with_label("Event Toggle");
    gtk_menu_shell_append(GTK_MENU_SHELL(menu_bar), event_item);
    g_timeout_add(500, toggle_active, event_item);
    gtk_box_pack_start(GTK_BOX(box), menu_bar, FALSE, FALSE, 0);
    gtk_container_add(GTK_CONTAINER(window), box);

    gtk_widget_show_all(window);
    gtk_main();
    return 0;
}
