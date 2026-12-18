# Classify

Nebula uses the LAS point classes. Classes control what is drawn, what can be
selected and what is exported.

## The Classes panel

The **Classes** group lists the classes present in the open clouds plus any
you create, with the standard LAS 1.4 names: 0 Never classified,
1 Unclassified, 2 Ground, 3 to 5 Low, Medium and High Vegetation,
6 Building, 7 Low Noise, 9 Water, 18 High Noise, and so on. Codes without a
standard name are shown as "Class N".

Each row has:

- an **eye**: show or hide the class. Alt-click shows only this class. Hidden
  points are not drawn and cannot be selected;
- a colour swatch, the code and the name;
- a "last used" tag on the class that Enter assigns;
- an **export** icon: whether the class is written when you export.

Right-click a class for **Assign selection here**, **Select points**, **Show
only this**, **Rename…**, **Recolour…** and **Remove class**. You can remove
only a class you created, that no edit uses and no cloud contains.

To see classes in the viewport, set the colour mode to **Classification**
(View > Color by), or **Class** in the Display menu on the view bar.

Clouds converted by an older version of Nebula have no classification. Use
**Rebuild cache** on the cloud (right-click in the Scene panel) to import it
from a LAS source.

## Selecting the points of a class

**Select points** starts a [pending selection](select.md#the-pending-selection)
of the class's points in the selected cloud, replacing any selection you had.
Clipped points are not selected. You can then delete, assign or
[split](select.md#splitting-a-cloud) them, or refine the selection with a lasso
or plane in **Add** or **Subtract** mode.

The entry is disabled for a hidden class ("Show the class first"), when not
exactly one cloud is selected ("Select one cloud first"), and while the Register
tool is active ("The selection is the registration region").

To move several classes into clouds of their own in one step, use
[Split by class](select.md#by-class).

## Assigning points to a class

1. Select points with the [lasso, plane](select.md), a [filter](filters.md) or
   a class's **Select points**.
2. Choose the class:
   - **Enter** assigns the last class you used;
   - **Assign to ▾** on the floating bar, Edit > Assign to, or right-click a
     class > Assign selection here, picks any class;
   - **New class…** creates a class and assigns the points to it.

After a [Vegetation](filters.md#vegetation) run, **Enter** assigns the
vegetation class (3, 4 or 5) instead of your last class.

Each assignment is one undo step.

## New class

![The New class dialog](../images/new_class_dialog.png)

Click **+** in the Classes panel, choose Classes > New class…, or New class…
on the selection bar. Enter a **Name**, a **Code** (0 to 255) and a
**Colour**. If the name matches a standard LAS name, the standard code and
colour are filled in. Any other name gets the lowest free code from 64 up.

## Deleted points

Deleting a selection moves the points into a new class in the
**Deleted · N layers** group, named after the tool that made it (for example
"Deleted — Plane #2"). Deleted classes start hidden and are not exported.

- Click a deleted row's eye to see what it removed.
- Right-click a deleted row for **Show**, **Restore to source class** and
  **Restore all deleted**.
- **Restore all deleted** is also in the Classes menu and the Classify group
  on the rail.

Restoring is one undo step.
