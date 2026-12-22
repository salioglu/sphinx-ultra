Images
======

Plain
-----

.. image:: img/dot.png

.. image:: img/wide.gif
   :alt: A GIF, 24 by 16

.. image:: img/photo.jpg
   :alt: A JPEG, 16 by 8
   :loading: lazy

Scale
-----

.. image:: img/dot.png
   :scale: 50

.. image:: img/wide.gif
   :scale: 200 %

.. image:: img/photo.jpg
   :scale: 75
   :alt: scaled JPEG

.. image:: img/dot.png
   :scale: 33

Width and height
----------------

.. image:: img/dot.png
   :width: 80

.. image:: img/dot.png
   :height: 3em

.. image:: img/dot.png
   :width: 50%
   :height: 60px
   :scale: 50

.. image:: img/dot.png
   :width: 100px
   :scale: 150

.. image:: img/photo.jpg
   :height: 20
   :scale: 30
   :align: right
   :class: framed no-scaled-link

Linked
------

.. image:: img/dot.png
   :target: https://example.org/
   :width: 20

.. image:: img/wide.gif
   :target: Figures_
   :scale: 50

Figures
-------

.. figure:: img/photo.jpg
   :figwidth: 300px
   :alt: figure alt
   :align: center
   :figclass: boxed
   :name: the-figure

   The caption with *emphasis*.

   The legend paragraph.

.. figure:: img/dot.png
   :figwidth: 50%
   :scale: 200
   :target: https://example.org/figure

   Caption only.

.. figure:: img/wide.gif
   :width: 96px

Inline
------

A plain |dot| and a scaled |scaled| substitution image.

.. |dot| image:: img/dot.png
.. |scaled| image:: img/wide.gif
   :scale: 50
   :alt: inline GIF

Candidates
----------

.. image:: img/chart.*
   :width: 64
