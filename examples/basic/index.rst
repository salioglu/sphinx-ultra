Welcome to Sphinx Ultra Basic Example
====================================

This is a basic example project demonstrating the core features of Sphinx Ultra.

Getting Started
---------------

Sphinx Ultra is a high-performance Rust-based documentation builder that provides:

* **Fast builds** - Parallel processing for maximum speed
* **Live reload** - Instant preview of changes during development
* **Modern themes** - Beautiful, responsive documentation
* **Easy configuration** - Simple YAML-based setup

Features
--------

Performance
~~~~~~~~~~~

Sphinx Ultra is designed for speed:

.. code-block:: bash

   # Build 1000 files in under 10 seconds
   sphinx-ultra build --source . --output _build

Constraint Validation
~~~~~~~~~~~~~~~~~~~~

**NEW!** Advanced constraint validation system inspired by sphinx-needs:

* **Content validation** - Validate documentation items against configurable rules
* **Expression engine** - Support for complex boolean expressions (==, !=, and, or, in)  
* **Severity levels** - Info, warning, error, and critical failure actions
* **Template messages** - Customizable error messages with variable substitution
* **Auto-styling** - Automatic style application based on constraint failures

See :doc:`validation-examples` for examples with both passing and failing constraints.

Configuration
~~~~~~~~~~~~~

Simple YAML configuration:

.. code-block:: yaml

   project: "Sphinx Ultra Basic Example"
   version: "1.0.0"
   html_theme: "alabaster"

Usage Examples
--------------

Basic Commands
~~~~~~~~~~~~~~

Build documentation:

.. code-block:: bash

   sphinx-ultra build --source . --output _build

Start development server:

.. code-block:: bash

   sphinx-ultra serve --source . --port 8000

Constraint Validation Demo
~~~~~~~~~~~~~~~~~~~~~~~~~~

Run the constraint validation example:

.. code-block:: bash

   cargo run --example constraint_validation

This will show you working validation with both passing and failing constraints.

Advanced Usage
~~~~~~~~~~~~~~

With custom configuration:

.. code-block:: bash

   sphinx-ultra build --config custom.yaml --jobs 8

API Reference
-------------

For detailed API documentation, see :doc:`api`.

.. toctree::
   :maxdepth: 2
   :caption: Contents:

   getting-started
   configuration
   validation-examples
   api
   examples

Indices and tables
==================

* :ref:`genindex`
* :ref:`modindex`
* :ref:`search`
